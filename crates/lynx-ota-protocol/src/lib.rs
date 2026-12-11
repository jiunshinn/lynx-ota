//! Shared protocol for lynx-ota.
//!
//! * [`Manifest`] describes one release: which app, channel and platform it
//!   targets, the Lynx engine version it needs, and the hash of its archive.
//! * [`SignedManifest`] wraps the manifest JSON with an Ed25519 signature. The
//!   signature covers the exact payload bytes, so no JSON canonicalization is
//!   needed. Clients verify it with public keys compiled into the app.
//! * [`api`] holds the HTTP request and response types.
//! * [`version`] and [`rollout`] hold the targeting rules the server applies.

pub mod api;
pub mod rollout;
pub mod signing;
pub mod version;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use signing::{SignedManifest, SigningKey, TrustedKeys, VerifyingKey};

#[derive(Debug, thiserror::Error)]
pub enum ProtocolError {
    #[error("unknown signing key id `{0}`")]
    UnknownKey(String),
    #[error("invalid signature")]
    BadSignature,
    #[error("invalid key: {0}")]
    BadKey(String),
    #[error("invalid manifest: {0}")]
    InvalidManifest(String),
    #[error("malformed manifest JSON: {0}")]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Ios,
    Android,
    Harmony,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Ios => "ios",
            Platform::Android => "android",
            Platform::Harmony => "harmony",
        }
    }
}

impl std::str::FromStr for Platform {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "ios" => Ok(Platform::Ios),
            "android" => Ok(Platform::Android),
            "harmony" => Ok(Platform::Harmony),
            other => Err(format!(
                "unknown platform `{other}` (expected ios, android or harmony)"
            )),
        }
    }
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// One release of a Lynx app's bundles.
///
/// The archive is a gzipped tar of the build output (main bundle, lazy
/// bundles, assets). `entry` is the main bundle's path inside it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub release_id: String,
    pub app_id: String,
    pub channel: String,
    pub platform: Platform,
    pub entry: String,
    /// Lowest Lynx engine version that can run these bundles. Older engines
    /// fail with error 10204, so the server never offers the release to them.
    pub min_engine_version: String,
    /// Identifies the native side (native modules, custom elements) the
    /// bundles were built against. Must match the app's value exactly.
    pub native_fingerprint: String,
    pub archive_sha256: String,
    pub archive_size: u64,
    /// Unix seconds.
    pub created_at: u64,
}

impl Manifest {
    pub fn validate(&self) -> Result<(), ProtocolError> {
        let bad = |m: String| Err(ProtocolError::InvalidManifest(m));
        if !is_valid_id(&self.release_id) {
            return bad(format!(
                "release_id `{}` must be 1-64 chars of [A-Za-z0-9._-]",
                self.release_id
            ));
        }
        for (name, value) in [("app_id", &self.app_id), ("channel", &self.channel)] {
            if !is_valid_id(value) {
                return bad(format!(
                    "{name} `{value}` must be 1-64 chars of [A-Za-z0-9._-]"
                ));
            }
        }
        if !is_safe_relative_path(&self.entry) {
            return bad(format!(
                "entry `{}` must be a relative path inside the archive",
                self.entry
            ));
        }
        if version::parse(&self.min_engine_version).is_none() {
            return bad(format!(
                "min_engine_version `{}` is not a dotted version",
                self.min_engine_version
            ));
        }
        if self.native_fingerprint.is_empty() || self.native_fingerprint.len() > 256 {
            return bad("native_fingerprint must be 1-256 chars".into());
        }
        if self.archive_sha256.len() != 64 || hex::decode(&self.archive_sha256).is_err() {
            return bad("archive_sha256 must be 64 hex chars".into());
        }
        Ok(())
    }
}

/// IDs become directory names on the server and the device, so keep them to
/// a small, path-safe character set.
pub fn is_valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s != "."
        && s != ".."
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A `/`-separated relative path with no empty, `.` or `..` segments.
pub fn is_safe_relative_path(p: &str) -> bool {
    !p.is_empty()
        && !p.starts_with('/')
        && !p.contains('\\')
        && !p.contains('\0')
        && p.split('/')
            .all(|seg| !seg.is_empty() && seg != "." && seg != "..")
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_paths() {
        assert!(is_safe_relative_path("main.lynx.bundle"));
        assert!(is_safe_relative_path("lazy/a.bundle"));
        for p in ["", "/etc/passwd", "../x", "a/../b", "a//b", "./a", "a\\b"] {
            assert!(!is_safe_relative_path(p), "{p}");
        }
    }

    #[test]
    fn ids() {
        assert!(is_valid_id("1733900000-ab12cd"));
        for id in ["", ".", "..", "a/b", "a b", &"x".repeat(65)] {
            assert!(!is_valid_id(id), "{id}");
        }
    }
}
