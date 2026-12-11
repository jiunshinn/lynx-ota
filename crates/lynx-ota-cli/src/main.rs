use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{bail, Context, Result};
use clap::{Args, Parser, Subcommand};
use lynx_ota_cli::{prepare_release, Admin, ReleaseSpec};
use lynx_ota_protocol::api::{ReleasePatch, ReleaseSummary};
use lynx_ota_protocol::signing::{
    decode_signing_key, encode_public_key, encode_signing_key, generate_signing_key,
};
use lynx_ota_protocol::{is_valid_id, Platform};

/// Build, sign and publish over-the-air releases of Lynx bundles.
#[derive(Parser)]
#[command(name = "lynx-ota", version)]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Create an Ed25519 signing key pair.
    Keygen {
        /// Key ID embedded in manifests, e.g. `prod-2026`.
        #[arg(long)]
        key_id: String,
        #[arg(long, default_value = "keys")]
        out_dir: PathBuf,
    },
    /// Optionally build, then pack, sign and publish a release.
    Release(ReleaseArgs),
    /// List releases.
    List {
        #[command(flatten)]
        server: ServerArgs,
        #[arg(long)]
        app_id: Option<String>,
        #[arg(long)]
        channel: Option<String>,
        #[arg(long)]
        platform: Option<Platform>,
    },
    /// Change a release's rollout percentage (0 pauses it for new devices).
    Rollout {
        #[command(flatten)]
        server: ServerArgs,
        release_id: String,
        percent: u8,
    },
    /// Withdraw a release. Devices on it move to the previous eligible
    /// release, or to the embedded bundle.
    Disable {
        #[command(flatten)]
        server: ServerArgs,
        release_id: String,
    },
    /// Re-enable a disabled or auto-halted release.
    Enable {
        #[command(flatten)]
        server: ServerArgs,
        release_id: String,
    },
}

#[derive(Args)]
struct ServerArgs {
    #[arg(long, env = "OTA_SERVER")]
    server: String,
    #[arg(long, env = "OTA_ADMIN_TOKEN", hide_env_values = true)]
    token: String,
}

#[derive(Args)]
struct ReleaseArgs {
    #[command(flatten)]
    server: ServerArgs,
    #[arg(long, env = "OTA_APP_ID")]
    app_id: String,
    #[arg(long, default_value = "production")]
    channel: String,
    #[arg(long)]
    platform: Platform,
    /// Build output directory (rspeedy writes to `dist`).
    #[arg(long, default_value = "dist")]
    dist: PathBuf,
    /// Main bundle path inside the dist directory.
    #[arg(long, default_value = "main.lynx.bundle")]
    entry: String,
    /// Lowest Lynx engine version that can run this build. Keep it in sync
    /// with the engine version your Lynx build targets.
    #[arg(long)]
    min_engine: String,
    /// Must equal the native fingerprint compiled into the app builds that
    /// should receive this release.
    #[arg(long)]
    native_fingerprint: String,
    #[arg(long, default_value_t = 100)]
    rollout: u8,
    /// Shell command to run first, e.g. "npm run build".
    #[arg(long)]
    build: Option<String>,
    /// Private key file from `keygen`. The key ID defaults to its file stem.
    #[arg(long, env = "OTA_SIGNING_KEY_FILE", conflicts_with = "key_base64")]
    key_file: Option<PathBuf>,
    /// Private key as base64, for CI secrets.
    #[arg(long, env = "OTA_SIGNING_KEY", hide_env_values = true)]
    key_base64: Option<String>,
    #[arg(long, env = "OTA_KEY_ID")]
    key_id: Option<String>,
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Keygen { key_id, out_dir } => keygen(&key_id, &out_dir),
        Cmd::Release(a) => release(a),
        Cmd::List {
            server,
            app_id,
            channel,
            platform,
        } => {
            let list = Admin::new(&server.server, &server.token).list(
                app_id.as_deref(),
                channel.as_deref(),
                platform,
            )?;
            println!(
                "{:<26} {:<10} {:<8} {:>7} {:>8} {:>6} {:>6}  status",
                "release", "channel", "platform", "engine", "rollout", "ok", "fail"
            );
            for r in &list {
                print_row(r);
            }
            Ok(())
        }
        Cmd::Rollout {
            server,
            release_id,
            percent,
        } => {
            if percent > 100 {
                bail!("percent must be 0-100");
            }
            patch(
                &server,
                &release_id,
                ReleasePatch {
                    rollout_percent: Some(percent),
                    disabled: None,
                },
            )
        }
        Cmd::Disable { server, release_id } => patch(
            &server,
            &release_id,
            ReleasePatch {
                rollout_percent: None,
                disabled: Some(true),
            },
        ),
        Cmd::Enable { server, release_id } => patch(
            &server,
            &release_id,
            ReleasePatch {
                rollout_percent: None,
                disabled: Some(false),
            },
        ),
    }
}

fn keygen(key_id: &str, out_dir: &Path) -> Result<()> {
    if !is_valid_id(key_id) {
        bail!("key id must be 1-64 chars of [A-Za-z0-9._-]");
    }
    fs::create_dir_all(out_dir)?;
    let priv_path = out_dir.join(format!("{key_id}.key"));
    let pub_path = out_dir.join(format!("{key_id}.pub"));
    if priv_path.exists() {
        bail!("{} already exists", priv_path.display());
    }
    let key = generate_signing_key();
    write_private(&priv_path, &encode_signing_key(&key))?;
    let public = encode_public_key(&key.verifying_key());
    fs::write(&pub_path, format!("{public}\n"))?;
    println!(
        "private key: {} (keep it out of git; store it as a CI secret)",
        priv_path.display()
    );
    println!("public key:  {}", pub_path.display());
    println!();
    println!("server:  OTA_TRUSTED_KEYS={key_id}={public}");
    println!("app:     trustedKeys = [\"{key_id}\": \"{public}\"]");
    Ok(())
}

#[cfg(unix)]
fn write_private(path: &Path, contents: &str) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut f = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    f.write_all(contents.as_bytes())?;
    Ok(())
}

#[cfg(not(unix))]
fn write_private(path: &Path, contents: &str) -> Result<()> {
    fs::write(path, contents)?;
    Ok(())
}

fn release(a: ReleaseArgs) -> Result<()> {
    if a.rollout > 100 {
        bail!("rollout must be 0-100");
    }
    let (key, key_id) = match (&a.key_file, &a.key_base64) {
        (Some(path), _) => {
            let k = decode_signing_key(
                &fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?,
            )?;
            let id = a
                .key_id
                .clone()
                .or_else(|| path.file_stem().map(|s| s.to_string_lossy().into_owned()));
            (k, id)
        }
        (None, Some(b64)) => (decode_signing_key(b64)?, a.key_id.clone()),
        (None, None) => bail!("pass --key-file or set OTA_SIGNING_KEY"),
    };
    let key_id = key_id.context("pass --key-id")?;

    if let Some(cmd) = &a.build {
        eprintln!("building: {cmd}");
        let status = Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .status()
            .context("running build command")?;
        if !status.success() {
            bail!("build command failed with {status}");
        }
    }

    let spec = ReleaseSpec {
        app_id: a.app_id,
        channel: a.channel,
        platform: a.platform,
        entry: a.entry,
        min_engine_version: a.min_engine,
        native_fingerprint: a.native_fingerprint,
    };
    let (signed, archive) = prepare_release(&spec, &a.dist, &key_id, &key)?;
    eprintln!("packed {} bytes, uploading...", archive.len());
    let summary =
        Admin::new(&a.server.server, &a.server.token).publish(&signed, &archive, a.rollout)?;
    println!(
        "published {} to {}/{} at {}%",
        summary.manifest.release_id,
        summary.manifest.channel,
        summary.manifest.platform,
        summary.rollout_percent
    );
    Ok(())
}

fn patch(server: &ServerArgs, id: &str, p: ReleasePatch) -> Result<()> {
    let r = Admin::new(&server.server, &server.token).patch(id, &p)?;
    print_row(&r);
    Ok(())
}

fn print_row(r: &ReleaseSummary) {
    let status = if r.disabled {
        "disabled"
    } else if r.auto_halted {
        "auto-halted"
    } else {
        "live"
    };
    println!(
        "{:<26} {:<10} {:<8} {:>7} {:>7}% {:>6} {:>6}  {status}",
        r.manifest.release_id,
        r.manifest.channel,
        r.manifest.platform,
        r.manifest.min_engine_version,
        r.rollout_percent,
        r.successes,
        r.failures
    );
}
