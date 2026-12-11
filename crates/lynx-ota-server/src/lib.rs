//! lynx-ota update server.
//!
//! Storage is a plain directory, so a single instance needs no database:
//!
//! ```text
//! <data_dir>/staging/<id>.tar.gz        uploaded, not yet published
//! <data_dir>/releases/<id>/archive.tar.gz
//! <data_dir>/releases/<id>/manifest.json   SignedManifest from the CLI
//! <data_dir>/releases/<id>/meta.json       rollout, kill switch, counters
//! ```
//!
//! The server never holds a private key. It verifies each uploaded manifest
//! against the same public keys the apps trust, and only stores metadata it
//! is allowed to change (rollout percentage, disabled flag) outside the
//! signed payload.

mod select;

use std::collections::BTreeMap;
use std::path::{Path as FsPath, PathBuf};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use lynx_ota_protocol::api::{
    ReleasePatch, ReleaseSummary, Report, ReportOutcome, UpdateQuery, UpdateResponse,
};
use lynx_ota_protocol::{is_valid_id, sha256_hex, Manifest, Platform, SignedManifest, TrustedKeys};
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

#[derive(Clone)]
pub struct Config {
    pub data_dir: PathBuf,
    pub admin_token: String,
    pub trusted_keys: TrustedKeys,
    /// Auto-halt needs at least this many failure reports...
    pub halt_min_failures: u64,
    /// ...and at least this failure percentage of all reports.
    pub halt_failure_percent: u8,
    pub max_archive_bytes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Meta {
    /// Publish order. Newer releases win when several match.
    seq: u64,
    rollout_percent: u8,
    disabled: bool,
    auto_halted: bool,
    successes: u64,
    failures: u64,
}

#[derive(Debug, Clone)]
struct Release {
    manifest: Manifest,
    signed: SignedManifest,
    meta: Meta,
}

impl Release {
    fn summary(&self) -> ReleaseSummary {
        ReleaseSummary {
            manifest: self.manifest.clone(),
            rollout_percent: self.meta.rollout_percent,
            disabled: self.meta.disabled,
            auto_halted: self.meta.auto_halted,
            successes: self.meta.successes,
            failures: self.meta.failures,
        }
    }
}

struct AppState {
    cfg: Config,
    releases: RwLock<BTreeMap<String, Release>>,
}

type Shared = Arc<AppState>;

pub async fn build_app(cfg: Config) -> anyhow::Result<Router> {
    anyhow::ensure!(
        cfg.admin_token.len() >= 16,
        "admin token must be at least 16 characters"
    );
    anyhow::ensure!(
        !cfg.trusted_keys.is_empty(),
        "no trusted public keys configured"
    );
    tokio::fs::create_dir_all(cfg.data_dir.join("releases")).await?;
    tokio::fs::create_dir_all(cfg.data_dir.join("staging")).await?;
    let releases = load_releases(&cfg).await?;
    tracing::info!(count = releases.len(), "loaded releases");

    let max = cfg.max_archive_bytes;
    let state = Arc::new(AppState {
        cfg,
        releases: RwLock::new(releases),
    });
    Ok(Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/update", get(check_update))
        .route("/v1/reports", post(report))
        .route("/v1/releases", get(list_releases))
        .route("/v1/releases/{id}", axum::routing::patch(patch_release))
        .route(
            "/v1/releases/{id}/archive",
            get(download_archive).put(upload_archive),
        )
        .route("/v1/releases/{id}/manifest", put(publish_manifest))
        .layer(DefaultBodyLimit::max(max))
        .with_state(state))
}

async fn load_releases(cfg: &Config) -> anyhow::Result<BTreeMap<String, Release>> {
    let mut out = BTreeMap::new();
    let mut dir = tokio::fs::read_dir(cfg.data_dir.join("releases")).await?;
    while let Some(e) = dir.next_entry().await? {
        let name = e.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let load = async {
            let signed: SignedManifest =
                serde_json::from_slice(&tokio::fs::read(e.path().join("manifest.json")).await?)?;
            let meta: Meta =
                serde_json::from_slice(&tokio::fs::read(e.path().join("meta.json")).await?)?;
            // Re-verifying on load means removing a key from the trusted list
            // also withdraws every release signed with it.
            let manifest = signed.verify(&cfg.trusted_keys)?;
            anyhow::ensure!(
                manifest.release_id == name,
                "directory name does not match release_id"
            );
            anyhow::Ok(Release {
                manifest,
                signed,
                meta,
            })
        };
        match load.await {
            Ok(r) => {
                out.insert(name, r);
            }
            Err(err) => tracing::warn!(release = %name, %err, "skipping release"),
        }
    }
    Ok(out)
}

// ---- errors and auth ----

struct ApiError(StatusCode, String);

impl ApiError {
    fn bad_request(m: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, m.into())
    }
    fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "release not found".into())
    }
    fn conflict(m: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, m.into())
    }
}

impl<E: std::fmt::Display> From<E> for ApiError {
    fn from(e: E) -> Self {
        tracing::error!(error = %e, "internal error");
        Self(StatusCode::INTERNAL_SERVER_ERROR, "internal error".into())
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

type ApiResult<T> = Result<T, ApiError>;

fn require_admin(headers: &HeaderMap, cfg: &Config) -> ApiResult<()> {
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if constant_time_eq(given.as_bytes(), cfg.admin_token.as_bytes()) {
        Ok(())
    } else {
        Err(ApiError(
            StatusCode::UNAUTHORIZED,
            "missing or invalid admin token".into(),
        ))
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn check_id(id: &str) -> ApiResult<()> {
    if is_valid_id(id) {
        Ok(())
    } else {
        Err(ApiError::bad_request("invalid release id"))
    }
}

// ---- public endpoints ----

async fn check_update(
    State(s): State<Shared>,
    Query(q): Query<UpdateQuery>,
) -> Json<UpdateResponse> {
    let releases = s.releases.read().await;
    Json(select::select(
        releases.values().map(|r| (&r.manifest, &r.signed, &r.meta)),
        &q,
    ))
}

async fn download_archive(State(s): State<Shared>, Path(id): Path<String>) -> ApiResult<Response> {
    check_id(&id)?;
    if !s.releases.read().await.contains_key(&id) {
        return Err(ApiError::not_found());
    }
    let bytes = tokio::fs::read(
        s.cfg
            .data_dir
            .join("releases")
            .join(&id)
            .join("archive.tar.gz"),
    )
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/gzip"),
            // Release IDs are immutable, so the archive can be cached forever.
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        bytes,
    )
        .into_response())
}

async fn report(State(s): State<Shared>, Json(r): Json<Report>) -> ApiResult<StatusCode> {
    let mut releases = s.releases.write().await;
    let Some(rel) = releases.get_mut(&r.release_id) else {
        return Ok(StatusCode::NO_CONTENT);
    };
    match r.outcome {
        ReportOutcome::Success => rel.meta.successes += 1,
        ReportOutcome::LoadError | ReportOutcome::Crash => {
            rel.meta.failures += 1;
            tracing::warn!(release = %r.release_id, outcome = ?r.outcome, message = ?r.message, "failure report");
        }
    }
    let (failures, total) = (rel.meta.failures, rel.meta.successes + rel.meta.failures);
    if !rel.meta.auto_halted
        && failures >= s.cfg.halt_min_failures
        && failures * 100 >= total * u64::from(s.cfg.halt_failure_percent)
    {
        rel.meta.auto_halted = true;
        tracing::error!(release = %r.release_id, failures, total, "auto-halted release");
    }
    write_meta(&s.cfg.data_dir, &r.release_id, &rel.meta).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---- admin endpoints ----

async fn upload_archive(
    State(s): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> ApiResult<StatusCode> {
    require_admin(&headers, &s.cfg)?;
    check_id(&id)?;
    if s.releases.read().await.contains_key(&id) {
        return Err(ApiError::conflict("release already published"));
    }
    write_atomic(
        &s.cfg.data_dir.join("staging").join(format!("{id}.tar.gz")),
        &body,
    )
    .await?;
    Ok(StatusCode::CREATED)
}

#[derive(Deserialize)]
struct PublishParams {
    rollout: Option<u8>,
}

async fn publish_manifest(
    State(s): State<Shared>,
    Path(id): Path<String>,
    Query(p): Query<PublishParams>,
    headers: HeaderMap,
    Json(signed): Json<SignedManifest>,
) -> ApiResult<(StatusCode, Json<ReleaseSummary>)> {
    require_admin(&headers, &s.cfg)?;
    check_id(&id)?;
    let manifest = signed
        .verify(&s.cfg.trusted_keys)
        .map_err(|e| ApiError::bad_request(format!("manifest rejected: {e}")))?;
    if manifest.release_id != id {
        return Err(ApiError::bad_request("release_id does not match the URL"));
    }
    let rollout = p.rollout.unwrap_or(100);
    if rollout > 100 {
        return Err(ApiError::bad_request("rollout must be 0-100"));
    }

    // Hold the write lock for the whole publish so two uploads of the same
    // id can't interleave.
    let mut releases = s.releases.write().await;
    if releases.contains_key(&id) {
        return Err(ApiError::conflict("release already published"));
    }
    let staged = s.cfg.data_dir.join("staging").join(format!("{id}.tar.gz"));
    let archive = tokio::fs::read(&staged)
        .await
        .map_err(|_| ApiError::bad_request("upload the archive before the manifest"))?;
    if archive.len() as u64 != manifest.archive_size
        || sha256_hex(&archive) != manifest.archive_sha256
    {
        return Err(ApiError::bad_request(
            "staged archive does not match the manifest's size and hash",
        ));
    }

    let seq = releases.values().map(|r| r.meta.seq).max().unwrap_or(0) + 1;
    let meta = Meta {
        seq,
        rollout_percent: rollout,
        disabled: false,
        auto_halted: false,
        successes: 0,
        failures: 0,
    };

    let root = s.cfg.data_dir.join("releases");
    let partial = root.join(format!(".{id}.partial"));
    let _ = tokio::fs::remove_dir_all(&partial).await;
    tokio::fs::create_dir_all(&partial).await?;
    tokio::fs::rename(&staged, partial.join("archive.tar.gz")).await?;
    write_atomic(
        &partial.join("manifest.json"),
        &serde_json::to_vec_pretty(&signed)?,
    )
    .await?;
    write_atomic(
        &partial.join("meta.json"),
        &serde_json::to_vec_pretty(&meta)?,
    )
    .await?;
    tokio::fs::rename(&partial, root.join(&id)).await?;

    let rel = Release {
        manifest,
        signed,
        meta,
    };
    let summary = rel.summary();
    tracing::info!(release = %id, app = %rel.manifest.app_id, channel = %rel.manifest.channel,
        platform = %rel.manifest.platform, rollout, "published release");
    releases.insert(id, rel);
    Ok((StatusCode::CREATED, Json(summary)))
}

#[derive(Deserialize)]
struct ListParams {
    app_id: Option<String>,
    channel: Option<String>,
    platform: Option<Platform>,
}

async fn list_releases(
    State(s): State<Shared>,
    Query(p): Query<ListParams>,
    headers: HeaderMap,
) -> ApiResult<Json<Vec<ReleaseSummary>>> {
    require_admin(&headers, &s.cfg)?;
    let releases = s.releases.read().await;
    let mut list: Vec<&Release> = releases
        .values()
        .filter(|r| p.app_id.as_ref().is_none_or(|a| &r.manifest.app_id == a))
        .filter(|r| p.channel.as_ref().is_none_or(|c| &r.manifest.channel == c))
        .filter(|r| p.platform.is_none_or(|pl| r.manifest.platform == pl))
        .collect();
    list.sort_by_key(|r| std::cmp::Reverse(r.meta.seq));
    Ok(Json(list.into_iter().map(Release::summary).collect()))
}

async fn patch_release(
    State(s): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(patch): Json<ReleasePatch>,
) -> ApiResult<Json<ReleaseSummary>> {
    require_admin(&headers, &s.cfg)?;
    check_id(&id)?;
    let mut releases = s.releases.write().await;
    let rel = releases.get_mut(&id).ok_or_else(ApiError::not_found)?;
    if let Some(pct) = patch.rollout_percent {
        if pct > 100 {
            return Err(ApiError::bad_request("rollout must be 0-100"));
        }
        rel.meta.rollout_percent = pct;
    }
    if let Some(disabled) = patch.disabled {
        rel.meta.disabled = disabled;
        if !disabled {
            rel.meta.auto_halted = false;
        }
    }
    write_meta(&s.cfg.data_dir, &id, &rel.meta).await?;
    tracing::info!(release = %id, ?patch, "patched release");
    Ok(Json(rel.summary()))
}

// ---- storage helpers ----

async fn write_meta(data_dir: &FsPath, id: &str, meta: &Meta) -> anyhow::Result<()> {
    write_atomic(
        &data_dir.join("releases").join(id).join("meta.json"),
        &serde_json::to_vec_pretty(meta)?,
    )
    .await
}

async fn write_atomic(path: &FsPath, bytes: &[u8]) -> anyhow::Result<()> {
    let tmp = path.with_extension("tmp");
    {
        let mut f = tokio::fs::File::create(&tmp).await?;
        tokio::io::AsyncWriteExt::write_all(&mut f, bytes).await?;
        f.sync_all().await?;
    }
    tokio::fs::rename(&tmp, path).await?;
    Ok(())
}
