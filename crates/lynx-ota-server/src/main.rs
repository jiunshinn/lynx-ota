use std::net::SocketAddr;
use std::path::PathBuf;

use clap::Parser;
use lynx_ota_protocol::TrustedKeys;
use lynx_ota_server::{build_app, Config};

/// Self-hosted OTA update server for Lynx apps.
#[derive(Parser)]
#[command(version)]
struct Args {
    #[arg(long, env = "OTA_BIND", default_value = "127.0.0.1:8080")]
    bind: SocketAddr,
    #[arg(long, env = "OTA_DATA_DIR", default_value = "./data")]
    data_dir: PathBuf,
    /// Bearer token the CLI uses for admin endpoints (at least 16 chars).
    #[arg(long, env = "OTA_ADMIN_TOKEN", hide_env_values = true)]
    admin_token: String,
    /// Public keys that may sign releases: `key_id=BASE64[,key_id=BASE64]`.
    #[arg(long, env = "OTA_TRUSTED_KEYS")]
    trusted_keys: String,
    #[arg(long, env = "OTA_HALT_MIN_FAILURES", default_value_t = 20)]
    halt_min_failures: u64,
    #[arg(long, env = "OTA_HALT_FAILURE_PERCENT", default_value_t = 20)]
    halt_failure_percent: u8,
    #[arg(long, env = "OTA_MAX_ARCHIVE_MB", default_value_t = 100)]
    max_archive_mb: usize,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();
    let args = Args::parse();
    let cfg = Config {
        data_dir: args.data_dir,
        admin_token: args.admin_token,
        trusted_keys: TrustedKeys::parse_list(&args.trusted_keys)?,
        halt_min_failures: args.halt_min_failures,
        halt_failure_percent: args.halt_failure_percent.min(100),
        max_archive_bytes: args.max_archive_mb * 1024 * 1024,
    };
    let app = build_app(cfg).await?;
    let listener = tokio::net::TcpListener::bind(args.bind).await?;
    tracing::info!(addr = %args.bind, "listening");
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}
