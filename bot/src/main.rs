#![forbid(unsafe_code)]
#![deny(unused_must_use)]

use lily_v2::{app::DiscordApplicationRuntime, config::Config};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if let Err(error) = dotenvy::dotenv()
        && !error.not_found()
    {
        return Err(error.into());
    }
    let config = Config::from_env()?;
    initialize_tracing(config.debug_enabled);

    let runtime = DiscordApplicationRuntime::new(config);
    if let Err(error) = runtime.start().await {
        tracing::error!(?error, "BOOT ERROR");
        return Err(error);
    }
    Ok(())
}

fn initialize_tracing(debug_enabled: bool) {
    let default = if debug_enabled { "debug" } else { "info" };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .compact()
        .init();
}
