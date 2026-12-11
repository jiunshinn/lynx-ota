//! On-device side of lynx-ota.
//!
//! The host app (through the Swift or Kotlin glue) drives one [`OtaClient`]:
//!
//! 1. At startup, call [`OtaClient::begin_launch`] once, before the first
//!    LynxView loads. It picks the bundle for this run and counts trial
//!    launches *before* anything is loaded, so a crash still counts.
//! 2. In the Lynx template provider, call [`OtaClient::resolve`] for each
//!    requested URL. `None` means "use the bundle embedded in the app".
//! 3. When Lynx reports first screen, call [`OtaClient::confirm_launch`].
//!    A release on trial becomes the current release.
//! 4. When Lynx reports an error before first screen, call
//!    [`OtaClient::report_launch_failure`]. A release on trial is discarded
//!    and the host should reload with the returned fallback.
//! 5. Call [`OtaClient::check_for_update`] from a background thread. It
//!    downloads and verifies a new release and stages it for the next launch.
//!
//! Release lifecycle on disk: `pending` (downloaded) -> `trial` (loaded on a
//! launch, not yet confirmed) -> `current` (rendered its first screen). The
//! previous current release is kept so the server can roll back to it
//! without a download. A trial that fails is added to `bad` and never
//! installed again.

mod fsutil;

use std::collections::HashSet;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use lynx_ota_protocol::api::{Report, ReportOutcome, UpdateResponse};
use lynx_ota_protocol::{
    is_safe_relative_path, is_valid_id, sha256_hex, version, Manifest, Platform, ProtocolError,
    SignedManifest, TrustedKeys,
};
use serde::{Deserialize, Serialize};

const STATE_FILE: &str = "state.json";
const MANIFEST_FILE: &str = "manifest.json";
const FILES_DIR: &str = "files";
const MAX_BAD_RELEASES: usize = 64;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("io: {0}")]
    Io(#[from] io::Error),
    #[error("http: {0}")]
    Http(String),
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("release rejected: {0}")]
    Rejected(String),
    #[error("invalid config: {0}")]
    Config(String),
}

pub type Result<T, E = ClientError> = std::result::Result<T, E>;

#[derive(Debug, Clone)]
pub struct ClientConfig {
    /// Base URL of the lynx-ota server, e.g. `https://ota.example.com`.
    pub server_url: String,
    pub app_id: String,
    pub channel: String,
    pub platform: Platform,
    /// The Lynx engine version compiled into this app build.
    pub engine_version: String,
    /// Must equal the `native_fingerprint` of releases built for this app
    /// build's native code.
    pub native_fingerprint: String,
    /// Stable, anonymous per-install ID. Used for rollout bucketing.
    pub device_id: String,
    /// App-private writable directory, e.g. Application Support on iOS or
    /// `filesDir` on Android.
    pub data_dir: PathBuf,
    pub trusted_keys: TrustedKeys,
    /// Launches a release may take without reaching first screen before it
    /// is discarded. 2 tolerates one unrelated crash.
    pub max_trial_launches: u32,
    pub max_extracted_bytes: u64,
    pub http_timeout: Duration,
}

impl ClientConfig {
    // Every argument is required; a builder would only hide that.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        server_url: impl Into<String>,
        app_id: impl Into<String>,
        channel: impl Into<String>,
        platform: Platform,
        engine_version: impl Into<String>,
        native_fingerprint: impl Into<String>,
        device_id: impl Into<String>,
        data_dir: impl Into<PathBuf>,
        trusted_keys: TrustedKeys,
    ) -> Self {
        Self {
            server_url: server_url.into(),
            app_id: app_id.into(),
            channel: channel.into(),
            platform,
            engine_version: engine_version.into(),
            native_fingerprint: native_fingerprint.into(),
            device_id: device_id.into(),
            data_dir: data_dir.into(),
            trusted_keys,
            max_trial_launches: 2,
            max_extracted_bytes: 512 * 1024 * 1024,
            http_timeout: Duration::from_secs(30),
        }
    }
}

/// The release selected for this launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveBundle {
    pub release_id: String,
    /// Directory holding the release's unpacked files.
    pub root_dir: PathBuf,
    /// Absolute path of the main bundle.
    pub entry_path: PathBuf,
    /// The release's path relative to `root_dir`.
    pub entry: String,
    /// True until the release renders its first screen for the first time.
    pub is_trial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    UpToDate,
    /// Downloaded, verified and staged for the next launch.
    Downloaded {
        release_id: String,
    },
    /// Already on disk (e.g. a server rollback to the previous release),
    /// staged without downloading.
    Staged {
        release_id: String,
    },
    /// The next launch uses the bundle embedded in the app.
    RevertScheduled,
    /// The server offered a release that already failed on this device.
    SkippedBadRelease {
        release_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureAction {
    /// No rollback: the release was already confirmed, or the error came
    /// after first screen.
    Ignored,
    /// The trial release was discarded. Reload the LynxView with this bundle,
    /// or with the embedded bundle if `None`.
    Reload(Option<ActiveBundle>),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct State {
    current: Option<String>,
    previous: Option<String>,
    pending: Option<String>,
    trial: Option<Trial>,
    bad: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Trial {
    release_id: String,
    launches: u32,
}

#[derive(Default)]
struct Inner {
    state: State,
    active: Option<ActiveBundle>,
    launched: bool,
    first_screen_done: bool,
}

pub struct OtaClient {
    cfg: ClientConfig,
    agent: ureq::Agent,
    inner: Mutex<Inner>,
}

impl OtaClient {
    pub fn new(cfg: ClientConfig) -> Result<Self> {
        for (name, v) in [("app_id", &cfg.app_id), ("channel", &cfg.channel)] {
            if !is_valid_id(v) {
                return Err(ClientError::Config(format!(
                    "{name} `{v}` must be 1-64 chars of [A-Za-z0-9._-]"
                )));
            }
        }
        if cfg.trusted_keys.is_empty() {
            return Err(ClientError::Config("trusted_keys is empty".into()));
        }
        if version::parse(&cfg.engine_version).is_none() {
            return Err(ClientError::Config(format!(
                "engine_version `{}` is not a dotted version",
                cfg.engine_version
            )));
        }
        if cfg.max_trial_launches == 0 {
            return Err(ClientError::Config(
                "max_trial_launches must be at least 1".into(),
            ));
        }
        fs::create_dir_all(cfg.data_dir.join("releases"))?;
        let tmp = cfg.data_dir.join("tmp");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp)?;

        // A missing or unreadable state file means "run the embedded bundle",
        // which is always safe.
        let state = fs::read(cfg.data_dir.join(STATE_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();

        let agent = ureq::AgentBuilder::new().timeout(cfg.http_timeout).build();
        Ok(Self {
            cfg,
            agent,
            inner: Mutex::new(Inner {
                state,
                ..Default::default()
            }),
        })
    }

    /// Chooses the bundle for this process. Call once per app launch, before
    /// the first LynxView loads; later calls return the same result.
    pub fn begin_launch(&self) -> Option<ActiveBundle> {
        let mut g = self.lock();
        if g.launched {
            return g.active.clone();
        }
        g.launched = true;

        let mut st = g.state.clone();
        let mut crashed = None;

        if let Some(p) = st.pending.take() {
            if self.load_bundle(&p, true).is_some() {
                st.trial = Some(Trial {
                    release_id: p,
                    launches: 0,
                });
            }
        }
        if let Some(t) = st.trial.as_mut() {
            if self.load_bundle(&t.release_id, true).is_none() {
                st.trial = None;
            } else {
                t.launches += 1;
                if t.launches > self.cfg.max_trial_launches {
                    crashed = Some(t.release_id.clone());
                }
            }
        }
        if let Some(id) = &crashed {
            push_bad(&mut st, id);
            st.trial = None;
        }
        if st
            .current
            .as_deref()
            .is_some_and(|c| self.load_bundle(c, false).is_none())
        {
            st.current = None;
        }

        let trial = st
            .trial
            .as_ref()
            .and_then(|t| self.load_bundle(&t.release_id, true));
        let current = st
            .current
            .as_deref()
            .and_then(|c| self.load_bundle(c, false));

        // The launch counter must be on disk before a trial bundle loads,
        // otherwise a crash loop would never be detected.
        let active = match self.save_state(&st) {
            Ok(()) => trial.or(current),
            Err(_) => current,
        };
        g.state = st;
        g.active = active.clone();
        drop(g);

        self.gc();
        if let Some(id) = crashed {
            self.report_async(
                id,
                ReportOutcome::Crash,
                Some("no first screen after max trial launches".into()),
            );
        }
        active
    }

    pub fn active_bundle(&self) -> Option<ActiveBundle> {
        self.lock().active.clone()
    }

    /// Maps a URL passed to the template provider to a file in the active
    /// release. Tries the URL as a relative path, then with `.bundle`
    /// appended (the Lynx iOS sample loads `main.lynx` as `main.lynx.bundle`).
    /// Returns `None` for absolute URLs, unsafe paths, or files the release
    /// doesn't contain, in which case the host loads its embedded copy.
    pub fn resolve(&self, url: &str) -> Option<PathBuf> {
        let active = self.active_bundle()?;
        if url.contains("://") {
            return None;
        }
        let rel = url.trim_start_matches("./").trim_start_matches('/');
        let rel = rel.split(['?', '#']).next().unwrap_or(rel);
        [rel.to_owned(), format!("{rel}.bundle")]
            .into_iter()
            .filter(|r| is_safe_relative_path(r))
            .map(|r| active.root_dir.join(r))
            .find(|p| p.is_file())
    }

    /// Call when Lynx reports first screen. Promotes a trial release to
    /// current and stops later errors in this process from rolling back.
    pub fn confirm_launch(&self) -> Result<()> {
        let mut g = self.lock();
        g.first_screen_done = true;
        let Some(active) = g.active.clone() else {
            return Ok(());
        };
        if !active.is_trial {
            return Ok(());
        }
        let mut st = g.state.clone();
        let still_trial = st
            .trial
            .as_ref()
            .is_some_and(|t| t.release_id == active.release_id);
        if still_trial {
            st.trial = None;
            if st.current.as_deref() != Some(&active.release_id) {
                st.previous = st.current.replace(active.release_id.clone());
            }
            self.save_state(&st)?;
            g.state = st;
        }
        if let Some(a) = g.active.as_mut() {
            a.is_trial = false;
        }
        drop(g);
        if still_trial {
            self.gc();
            self.report_async(active.release_id, ReportOutcome::Success, None);
        }
        Ok(())
    }

    /// Call when Lynx reports an error. Before first screen, a trial release
    /// is discarded and marked bad. Confirmed releases are reported but kept.
    pub fn report_launch_failure(&self, message: &str) -> Result<FailureAction> {
        let mut g = self.lock();
        let Some(active) = g.active.clone() else {
            return Ok(FailureAction::Ignored);
        };
        if g.first_screen_done {
            return Ok(FailureAction::Ignored);
        }
        if !active.is_trial {
            drop(g);
            self.report_async(
                active.release_id,
                ReportOutcome::LoadError,
                Some(truncate(message)),
            );
            return Ok(FailureAction::Ignored);
        }
        let mut st = g.state.clone();
        push_bad(&mut st, &active.release_id);
        if st
            .trial
            .as_ref()
            .is_some_and(|t| t.release_id == active.release_id)
        {
            st.trial = None;
        }
        self.save_state(&st)?;
        let fallback = st
            .current
            .as_deref()
            .and_then(|c| self.load_bundle(c, false));
        g.state = st;
        g.active = fallback.clone();
        drop(g);
        self.gc();
        self.report_async(
            active.release_id,
            ReportOutcome::LoadError,
            Some(truncate(message)),
        );
        Ok(FailureAction::Reload(fallback))
    }

    /// Asks the server for an update and stages it for the next launch.
    /// Blocking: call it off the main thread.
    pub fn check_for_update(&self) -> Result<CheckOutcome> {
        let (reported, bad) = {
            let g = self.lock();
            let st = &g.state;
            let reported = st
                .pending
                .clone()
                .or_else(|| st.trial.as_ref().map(|t| t.release_id.clone()))
                .or_else(|| st.current.clone());
            (reported, st.bad.join(","))
        };

        let mut req = self
            .agent
            .get(&format!("{}/v1/update", self.base_url()))
            .query("app_id", &self.cfg.app_id)
            .query("channel", &self.cfg.channel)
            .query("platform", self.cfg.platform.as_str())
            .query("engine_version", &self.cfg.engine_version)
            .query("native_fingerprint", &self.cfg.native_fingerprint)
            .query("device_id", &self.cfg.device_id);
        if let Some(r) = &reported {
            req = req.query("current_release", r);
        }
        if !bad.is_empty() {
            req = req.query("skip_releases", &bad);
        }
        let resp: UpdateResponse = req.call().map_err(http_err)?.into_json()?;

        match resp {
            UpdateResponse::None => Ok(CheckOutcome::UpToDate),
            UpdateResponse::RevertToEmbedded => {
                let mut g = self.lock();
                let mut st = g.state.clone();
                st.pending = None;
                st.trial = None;
                if st.current.is_some() {
                    st.previous = st.current.take();
                }
                self.save_state(&st)?;
                g.state = st;
                Ok(CheckOutcome::RevertScheduled)
            }
            UpdateResponse::Update {
                manifest,
                archive_url,
            } => {
                let m = manifest.verify(&self.cfg.trusted_keys)?;
                self.check_targeting(&m)?;
                if self.lock().state.bad.contains(&m.release_id) {
                    return Ok(CheckOutcome::SkippedBadRelease {
                        release_id: m.release_id,
                    });
                }
                if reported.as_deref() == Some(&m.release_id) {
                    return Ok(CheckOutcome::UpToDate);
                }
                if self.load_bundle(&m.release_id, true).is_some() {
                    self.stage(&m.release_id, None)?;
                    return Ok(CheckOutcome::Staged {
                        release_id: m.release_id,
                    });
                }
                let archive = self.download(&archive_url, &m)?;
                self.install(&m, &manifest, &archive)?;
                Ok(CheckOutcome::Downloaded {
                    release_id: m.release_id,
                })
            }
        }
    }

    // ---- internals ----

    fn lock(&self) -> MutexGuard<'_, Inner> {
        // A panic while holding the lock leaves plain data behind; keep going.
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn base_url(&self) -> &str {
        self.cfg.server_url.trim_end_matches('/')
    }

    fn release_dir(&self, id: &str) -> PathBuf {
        self.cfg.data_dir.join("releases").join(id)
    }

    fn save_state(&self, st: &State) -> io::Result<()> {
        fsutil::write_atomic(
            &self.cfg.data_dir.join(STATE_FILE),
            &serde_json::to_vec_pretty(st)?,
        )
    }

    fn load_bundle(&self, id: &str, is_trial: bool) -> Option<ActiveBundle> {
        if !is_valid_id(id) {
            return None;
        }
        let dir = self.release_dir(id);
        let signed: SignedManifest =
            serde_json::from_slice(&fs::read(dir.join(MANIFEST_FILE)).ok()?).ok()?;
        let m = signed.verify(&self.cfg.trusted_keys).ok()?;
        if m.release_id != id || self.check_targeting(&m).is_err() {
            return None;
        }
        let root_dir = dir.join(FILES_DIR);
        let entry_path = root_dir.join(&m.entry);
        entry_path.is_file().then_some(ActiveBundle {
            release_id: m.release_id,
            root_dir,
            entry_path,
            entry: m.entry,
            is_trial,
        })
    }

    /// Rejects signed releases meant for another app, channel, platform or
    /// native build. Without this, a valid signature from the same key could
    /// be replayed across apps.
    fn check_targeting(&self, m: &Manifest) -> Result<()> {
        let c = &self.cfg;
        let reject = |what: &str| {
            Err(ClientError::Rejected(format!(
                "{} targets a different {what}",
                m.release_id
            )))
        };
        if m.app_id != c.app_id {
            return reject("app");
        }
        if m.channel != c.channel {
            return reject("channel");
        }
        if m.platform != c.platform {
            return reject("platform");
        }
        if m.native_fingerprint != c.native_fingerprint {
            return reject("native fingerprint");
        }
        if !version::engine_satisfies(&c.engine_version, &m.min_engine_version) {
            return reject("Lynx engine version");
        }
        Ok(())
    }

    fn download(&self, archive_url: &str, m: &Manifest) -> Result<Vec<u8>> {
        let url = if archive_url.starts_with("https://") || archive_url.starts_with("http://") {
            archive_url.to_owned()
        } else {
            format!(
                "{}/{}",
                self.base_url(),
                archive_url.trim_start_matches('/')
            )
        };
        let resp = self.agent.get(&url).call().map_err(http_err)?;
        let mut buf = Vec::with_capacity(m.archive_size.min(64 * 1024 * 1024) as usize);
        resp.into_reader()
            .take(m.archive_size + 1)
            .read_to_end(&mut buf)?;
        if buf.len() as u64 != m.archive_size {
            return Err(ClientError::Rejected(format!(
                "archive is {} bytes, manifest says {}",
                buf.len(),
                m.archive_size
            )));
        }
        if sha256_hex(&buf) != m.archive_sha256 {
            return Err(ClientError::Rejected(
                "archive hash does not match the signed manifest".into(),
            ));
        }
        Ok(buf)
    }

    /// Unpacks a verified archive next to the releases directory, then moves
    /// it into place with one rename and stages it.
    fn install(&self, m: &Manifest, signed: &SignedManifest, archive: &[u8]) -> Result<()> {
        let tmp = self.cfg.data_dir.join("tmp").join(format!(
            "{}-{}",
            m.release_id,
            fsutil::random_suffix()
        ));
        let result = (|| -> Result<()> {
            fs::create_dir_all(tmp.join(FILES_DIR))?;
            fsutil::extract_tar_gz(archive, &tmp.join(FILES_DIR), self.cfg.max_extracted_bytes)?;
            if !tmp.join(FILES_DIR).join(&m.entry).is_file() {
                return Err(ClientError::Rejected(format!(
                    "archive has no entry file `{}`",
                    m.entry
                )));
            }
            fsutil::write_atomic(
                &tmp.join(MANIFEST_FILE),
                &serde_json::to_vec(signed).map_err(io::Error::other)?,
            )?;
            self.stage(&m.release_id, Some(&tmp))
        })();
        let _ = fs::remove_dir_all(&tmp);
        result
    }

    /// Marks a release as pending. If `from` is set, first moves that
    /// directory into place. Both happen under the lock so `gc` can't delete
    /// the release in between.
    fn stage(&self, id: &str, from: Option<&Path>) -> Result<()> {
        let mut g = self.lock();
        if let Some(from) = from {
            let dest = self.release_dir(id);
            if dest.exists() {
                fs::remove_dir_all(&dest)?;
            }
            fs::rename(from, &dest)?;
            fsutil::sync_dir(&self.cfg.data_dir.join("releases"));
        }
        let mut st = g.state.clone();
        st.pending = Some(id.to_owned());
        self.save_state(&st)?;
        g.state = st;
        drop(g);
        self.gc();
        Ok(())
    }

    /// Deletes release directories nothing refers to.
    fn gc(&self) {
        let g = self.lock();
        let st = &g.state;
        let keep: HashSet<&str> = [
            st.current.as_deref(),
            st.previous.as_deref(),
            st.pending.as_deref(),
            st.trial.as_ref().map(|t| t.release_id.as_str()),
            g.active.as_ref().map(|a| a.release_id.as_str()),
        ]
        .into_iter()
        .flatten()
        .collect();
        let Ok(entries) = fs::read_dir(self.cfg.data_dir.join("releases")) else {
            return;
        };
        for e in entries.flatten() {
            let name = e.file_name();
            if !keep.contains(name.to_string_lossy().as_ref()) {
                let _ = fs::remove_dir_all(e.path());
            }
        }
    }

    /// Fire-and-forget outcome report, so a slow network never delays a
    /// launch or a render callback.
    fn report_async(&self, release_id: String, outcome: ReportOutcome, message: Option<String>) {
        let agent = self.agent.clone();
        let url = format!("{}/v1/reports", self.base_url());
        let report = Report {
            release_id,
            device_id: self.cfg.device_id.clone(),
            outcome,
            message,
        };
        std::thread::spawn(move || {
            let _ = agent.post(&url).send_json(&report);
        });
    }
}

fn push_bad(st: &mut State, id: &str) {
    if !st.bad.iter().any(|b| b == id) {
        st.bad.push(id.to_owned());
    }
    if st.bad.len() > MAX_BAD_RELEASES {
        let excess = st.bad.len() - MAX_BAD_RELEASES;
        st.bad.drain(..excess);
    }
}

fn truncate(s: &str) -> String {
    s.chars().take(2000).collect()
}

fn http_err(e: ureq::Error) -> ClientError {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            ClientError::Http(format!("status {code}: {}", truncate(&body)))
        }
        ureq::Error::Transport(t) => ClientError::Http(t.to_string()),
    }
}

#[cfg(test)]
mod tests;
