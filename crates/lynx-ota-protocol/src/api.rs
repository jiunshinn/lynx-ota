//! HTTP API types.
//!
//! Public endpoints (called by apps):
//! * `GET  /v1/update?<UpdateQuery>` returns [`UpdateResponse`]
//! * `GET  /v1/releases/{id}/archive` returns the archive bytes
//! * `POST /v1/reports` takes a [`Report`]
//!
//! Admin endpoints (bearer token, called by the CLI):
//! * `PUT   /v1/releases/{id}/archive` uploads the archive (raw body)
//! * `PUT   /v1/releases/{id}/manifest?rollout=N` publishes a [`SignedManifest`]
//! * `GET   /v1/releases` returns `Vec<ReleaseSummary>`
//! * `PATCH /v1/releases/{id}` takes a [`ReleasePatch`]

use serde::{Deserialize, Serialize};

use crate::{Manifest, Platform, SignedManifest};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpdateQuery {
    pub app_id: String,
    pub channel: String,
    pub platform: Platform,
    pub engine_version: String,
    pub native_fingerprint: String,
    pub device_id: String,
    /// The OTA release the device runs or has staged. Absent when it runs the
    /// bundle embedded in the app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_release: Option<String>,
    /// Comma-separated releases that already failed on this device. The
    /// server never offers them, so a kill switch can fall back past them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_releases: Option<String>,
}

impl UpdateQuery {
    pub fn skipped(&self) -> impl Iterator<Item = &str> {
        self.skip_releases
            .as_deref()
            .unwrap_or("")
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum UpdateResponse {
    /// Keep what you have.
    None,
    /// Install this release. `archive_url` is absolute, or a path relative to
    /// the server URL.
    Update {
        manifest: SignedManifest,
        archive_url: String,
    },
    /// The device's release was disabled and nothing else applies. Go back to
    /// the bundle embedded in the app.
    RevertToEmbedded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportOutcome {
    /// The release rendered its first screen.
    Success,
    /// Lynx reported an error before the first screen.
    LoadError,
    /// The app died repeatedly before the first screen.
    Crash,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    pub release_id: String,
    pub device_id: String,
    pub outcome: ReportOutcome,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReleaseSummary {
    pub manifest: Manifest,
    pub rollout_percent: u8,
    pub disabled: bool,
    /// Set by the server when the failure rate crosses its threshold.
    pub auto_halted: bool,
    pub successes: u64,
    pub failures: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReleasePatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rollout_percent: Option<u8>,
    /// `false` also clears an automatic halt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disabled: Option<bool>,
}
