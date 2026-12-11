//! Library side of the `lynx-ota` CLI: packing, signing and the admin API
//! client. Kept separate from `main.rs` so the end-to-end tests can drive it.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{bail, Context, Result};
use flate2::write::GzEncoder;
use flate2::Compression;
use lynx_ota_protocol::api::{ReleasePatch, ReleaseSummary};
use lynx_ota_protocol::{
    is_safe_relative_path, sha256_hex, Manifest, Platform, SignedManifest, SigningKey,
};

/// What a release targets. Everything except the archive itself.
#[derive(Debug, Clone)]
pub struct ReleaseSpec {
    pub app_id: String,
    pub channel: String,
    pub platform: Platform,
    pub entry: String,
    pub min_engine_version: String,
    pub native_fingerprint: String,
}

/// Packs `dir` as a gzipped tar. Entries are sorted and timestamps and
/// owners zeroed, so the same files always give the same hash.
pub fn pack_dir(dir: &Path) -> Result<Vec<u8>> {
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files)?;
    files.sort();
    if files.is_empty() {
        bail!("{} contains no files", dir.display());
    }
    let mut b = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::best()));
    for rel in &files {
        let data = fs::read(dir.join(rel))?;
        let mut h = tar::Header::new_gnu();
        h.set_size(data.len() as u64);
        h.set_mode(0o644);
        h.set_mtime(0);
        h.set_uid(0);
        h.set_gid(0);
        h.set_cksum();
        b.append_data(&mut h, rel, data.as_slice())?;
    }
    Ok(b.into_inner()?.finish()?)
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<()> {
    for e in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let e = e?;
        let ty = e.file_type()?;
        let path = e.path();
        if ty.is_symlink() {
            bail!("symlinks are not supported in releases: {}", path.display());
        } else if ty.is_dir() {
            collect_files(root, &path, out)?;
        } else if ty.is_file() {
            let rel = path
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            if !is_safe_relative_path(&rel) {
                bail!("unsupported file name: {rel}");
            }
            out.push(rel);
        }
    }
    Ok(())
}

/// Packs `dist`, checks the entry file exists, and signs a manifest for it.
pub fn prepare_release(
    spec: &ReleaseSpec,
    dist: &Path,
    key_id: &str,
    key: &SigningKey,
) -> Result<(SignedManifest, Vec<u8>)> {
    if !dist.join(&spec.entry).is_file() {
        bail!("entry `{}` not found in {}", spec.entry, dist.display());
    }
    let archive = pack_dir(dist)?;
    let archive_sha256 = sha256_hex(&archive);
    let created_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    // Hash the target too, so the same build published to several
    // platforms or channels at once still gets distinct release IDs.
    let id_hash = sha256_hex(
        [
            spec.app_id.as_str(),
            spec.channel.as_str(),
            spec.platform.as_str(),
            spec.min_engine_version.as_str(),
            spec.native_fingerprint.as_str(),
            archive_sha256.as_str(),
        ]
        .join("\n")
        .as_bytes(),
    );
    let manifest = Manifest {
        release_id: format!("{created_at}-{}", &id_hash[..10]),
        app_id: spec.app_id.clone(),
        channel: spec.channel.clone(),
        platform: spec.platform,
        entry: spec.entry.clone(),
        min_engine_version: spec.min_engine_version.clone(),
        native_fingerprint: spec.native_fingerprint.clone(),
        archive_sha256,
        archive_size: archive.len() as u64,
        created_at,
    };
    let signed = SignedManifest::sign(&manifest, key_id, key)?;
    Ok((signed, archive))
}

/// Client for the server's admin endpoints.
pub struct Admin {
    base: String,
    token: String,
    agent: ureq::Agent,
}

impl Admin {
    pub fn new(server_url: &str, token: &str) -> Self {
        Self {
            base: server_url.trim_end_matches('/').to_owned(),
            token: token.to_owned(),
            agent: ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(300))
                .build(),
        }
    }

    fn auth(&self, req: ureq::Request) -> ureq::Request {
        req.set("Authorization", &format!("Bearer {}", self.token))
    }

    /// Uploads the archive, then the manifest. The server only makes the
    /// release visible once the manifest checks out against the archive.
    pub fn publish(
        &self,
        signed: &SignedManifest,
        archive: &[u8],
        rollout: u8,
    ) -> Result<ReleaseSummary> {
        let id = serde_json::from_str::<Manifest>(&signed.payload)?.release_id;
        self.auth(
            self.agent
                .put(&format!("{}/v1/releases/{id}/archive", self.base)),
        )
        .set("Content-Type", "application/gzip")
        .send_bytes(archive)
        .map_err(api_err)?;
        let summary = self
            .auth(
                self.agent
                    .put(&format!("{}/v1/releases/{id}/manifest", self.base)),
            )
            .query("rollout", &rollout.to_string())
            .send_json(signed)
            .map_err(api_err)?
            .into_json()?;
        Ok(summary)
    }

    pub fn list(
        &self,
        app_id: Option<&str>,
        channel: Option<&str>,
        platform: Option<Platform>,
    ) -> Result<Vec<ReleaseSummary>> {
        let mut req = self.auth(self.agent.get(&format!("{}/v1/releases", self.base)));
        if let Some(a) = app_id {
            req = req.query("app_id", a);
        }
        if let Some(c) = channel {
            req = req.query("channel", c);
        }
        if let Some(p) = platform {
            req = req.query("platform", p.as_str());
        }
        Ok(req.call().map_err(api_err)?.into_json()?)
    }

    pub fn patch(&self, release_id: &str, patch: &ReleasePatch) -> Result<ReleaseSummary> {
        Ok(self
            .auth(
                self.agent
                    .request("PATCH", &format!("{}/v1/releases/{release_id}", self.base)),
            )
            .send_json(patch)
            .map_err(api_err)?
            .into_json()?)
    }
}

fn api_err(e: ureq::Error) -> anyhow::Error {
    match e {
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            anyhow::anyhow!("server returned {code}: {body}")
        }
        ureq::Error::Transport(t) => anyhow::anyhow!("request failed: {t}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_ids_differ_per_target() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("main.lynx.bundle"), "main").unwrap();
        let key = lynx_ota_protocol::signing::generate_signing_key();
        let spec = |platform| ReleaseSpec {
            app_id: "demo".into(),
            channel: "production".into(),
            platform,
            entry: "main.lynx.bundle".into(),
            min_engine_version: "3.0".into(),
            native_fingerprint: "fp".into(),
        };
        let id = |p| {
            let (s, _) = prepare_release(&spec(p), dir.path(), "k", &key).unwrap();
            serde_json::from_str::<Manifest>(&s.payload)
                .unwrap()
                .release_id
        };
        assert_ne!(id(Platform::Ios), id(Platform::Android));
    }

    #[test]
    fn packing_is_deterministic() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("lazy")).unwrap();
        fs::write(dir.path().join("main.lynx.bundle"), "main").unwrap();
        fs::write(dir.path().join("lazy/a.bundle"), "a").unwrap();
        let a = pack_dir(dir.path()).unwrap();
        std::thread::sleep(Duration::from_millis(1100));
        fs::write(dir.path().join("lazy/a.bundle"), "a").unwrap();
        let b = pack_dir(dir.path()).unwrap();
        assert_eq!(sha256_hex(&a), sha256_hex(&b));
    }
}
