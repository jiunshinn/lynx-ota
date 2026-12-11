//! UniFFI surface of the lynx-ota client, used from Swift and Kotlin.
//!
//! Generated names: Swift `LynxOta(config:)`, `beginLaunch()`,
//! `resolve(url:)`; Kotlin `LynxOta(config)`, `beginLaunch()`,
//! `resolve(url)`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use lynx_ota_client as client;
use lynx_ota_protocol::TrustedKeys;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum OtaError {
    #[error("{0}")]
    Config(String),
    #[error("{0}")]
    Network(String),
    #[error("{0}")]
    Rejected(String),
    #[error("{0}")]
    Storage(String),
}

impl From<client::ClientError> for OtaError {
    fn from(e: client::ClientError) -> Self {
        use client::ClientError as E;
        match e {
            E::Config(m) => OtaError::Config(m),
            E::Http(m) => OtaError::Network(m),
            E::Io(e) => OtaError::Storage(e.to_string()),
            E::Protocol(e) => OtaError::Rejected(e.to_string()),
            E::Rejected(m) => OtaError::Rejected(m),
        }
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct OtaConfig {
    pub server_url: String,
    pub app_id: String,
    pub channel: String,
    /// "ios", "android" or "harmony".
    pub platform: String,
    pub engine_version: String,
    pub native_fingerprint: String,
    pub device_id: String,
    pub data_dir: String,
    /// key_id -> base64 Ed25519 public key.
    pub trusted_keys: HashMap<String, String>,
    #[uniffi(default = 2)]
    pub max_trial_launches: u32,
    #[uniffi(default = 30)]
    pub http_timeout_secs: u64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct OtaBundle {
    pub release_id: String,
    pub root_dir: String,
    pub entry_path: String,
    pub entry: String,
    pub is_trial: bool,
}

impl From<client::ActiveBundle> for OtaBundle {
    fn from(b: client::ActiveBundle) -> Self {
        Self {
            release_id: b.release_id,
            root_dir: b.root_dir.to_string_lossy().into_owned(),
            entry_path: b.entry_path.to_string_lossy().into_owned(),
            entry: b.entry,
            is_trial: b.is_trial,
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum OtaCheckResult {
    UpToDate,
    Downloaded { release_id: String },
    Staged { release_id: String },
    RevertScheduled,
    SkippedBadRelease { release_id: String },
}

impl From<client::CheckOutcome> for OtaCheckResult {
    fn from(o: client::CheckOutcome) -> Self {
        use client::CheckOutcome as C;
        match o {
            C::UpToDate => Self::UpToDate,
            C::Downloaded { release_id } => Self::Downloaded { release_id },
            C::Staged { release_id } => Self::Staged { release_id },
            C::RevertScheduled => Self::RevertScheduled,
            C::SkippedBadRelease { release_id } => Self::SkippedBadRelease { release_id },
        }
    }
}

#[derive(Debug, Clone, uniffi::Enum)]
pub enum OtaFailureAction {
    Ignored,
    /// Reload the LynxView. `bundle` is `None` for the embedded bundle.
    Reload {
        bundle: Option<OtaBundle>,
    },
}

#[derive(uniffi::Object)]
pub struct LynxOta(client::OtaClient);

#[uniffi::export]
impl LynxOta {
    #[uniffi::constructor]
    pub fn new(config: OtaConfig) -> Result<Arc<Self>, OtaError> {
        let platform = config.platform.parse().map_err(OtaError::Config)?;
        let mut keys = TrustedKeys::new();
        for (id, key) in &config.trusted_keys {
            keys.insert_base64(id.clone(), key)
                .map_err(|e| OtaError::Config(e.to_string()))?;
        }
        let mut cfg = client::ClientConfig::new(
            config.server_url,
            config.app_id,
            config.channel,
            platform,
            config.engine_version,
            config.native_fingerprint,
            config.device_id,
            config.data_dir,
            keys,
        );
        cfg.max_trial_launches = config.max_trial_launches;
        cfg.http_timeout = Duration::from_secs(config.http_timeout_secs);
        Ok(Arc::new(Self(client::OtaClient::new(cfg)?)))
    }

    /// Once per process, before the first LynxView loads.
    pub fn begin_launch(&self) -> Option<OtaBundle> {
        self.0.begin_launch().map(Into::into)
    }

    pub fn active_bundle(&self) -> Option<OtaBundle> {
        self.0.active_bundle().map(Into::into)
    }

    /// File path for a template URL, or `None` to use the embedded bundle.
    pub fn resolve(&self, url: String) -> Option<String> {
        self.0
            .resolve(&url)
            .map(|p| p.to_string_lossy().into_owned())
    }

    /// From Lynx's first-screen callback.
    pub fn confirm_launch(&self) -> Result<(), OtaError> {
        Ok(self.0.confirm_launch()?)
    }

    /// From Lynx's error callback.
    pub fn report_launch_failure(&self, message: String) -> Result<OtaFailureAction, OtaError> {
        Ok(match self.0.report_launch_failure(&message)? {
            client::FailureAction::Ignored => OtaFailureAction::Ignored,
            client::FailureAction::Reload(b) => OtaFailureAction::Reload {
                bundle: b.map(Into::into),
            },
        })
    }

    /// Blocking network call. Run it on a background thread.
    pub fn check_for_update(&self) -> Result<OtaCheckResult, OtaError> {
        Ok(self.0.check_for_update()?.into())
    }
}
