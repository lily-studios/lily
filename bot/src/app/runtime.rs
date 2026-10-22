//! Production Discord application runtime.

use std::{sync::Arc, time::Instant};

use parking_lot::RwLock;
use serenity::{client::Client, model::gateway::GatewayIntents};
use songbird::{SerenityInit, Songbird};

use crate::{commands, config::Config, events::LilyEventHandler, interactions::CommandRegistry};

use super::AppState;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationState {
    Created,
    Loading,
    Connecting,
    Ready,
    Stopped,
}

pub struct DiscordApplicationRuntime {
    state: Arc<RwLock<ApplicationState>>,
    started_at: Instant,
    config: Config,
}

impl DiscordApplicationRuntime {
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            state: Arc::new(RwLock::new(ApplicationState::Created)),
            started_at: Instant::now(),
            config,
        }
    }

    #[must_use]
    pub fn state(&self) -> ApplicationState {
        *self.state.read()
    }

    #[must_use]
    pub fn uptime_ms(&self) -> u128 {
        self.started_at.elapsed().as_millis()
    }

    pub async fn start(&self) -> anyhow::Result<()> {
        {
            let mut current = self.state.write();
            anyhow::ensure!(
                matches!(
                    *current,
                    ApplicationState::Created | ApplicationState::Stopped
                ),
                "Runtime is already running."
            );
            *current = ApplicationState::Loading;
        }
        let result = self.run().await;
        self.set_state(ApplicationState::Stopped);
        result
    }

    async fn run(&self) -> anyhow::Result<()> {
        let state = AppState::new(self.config.clone()).await?;
        let result = async {
            // A moderation bot must not report success when its audit store is unavailable.
            state.database.connect().await?;
            self.run_client(Arc::clone(&state)).await
        }
        .await;
        let disconnect = state.database.disconnect().await;
        match result {
            Err(error) => {
                if let Err(cleanup_error) = disconnect {
                    tracing::error!(?cleanup_error, "Database shutdown failed");
                }
                Err(error)
            }
            Ok(()) => disconnect.map_err(Into::into),
        }
    }

    async fn run_client(&self, state: Arc<AppState>) -> anyhow::Result<()> {
        let registry = Arc::new(CommandRegistry::new(commands::all_commands())?);
        tracing::info!(commands = registry.len(), "Interaction registry loaded");
        self.set_state(ApplicationState::Connecting);
        let handler = LilyEventHandler::new(Arc::clone(&state), registry, Arc::clone(&self.state));
        let voice_manager = Songbird::serenity();
        let mut client = Client::builder(&self.config.discord_token, lily_intents())
            .event_handler(handler)
            .register_songbird_with(Arc::clone(&voice_manager))
            .await?;
        let shard_manager = Arc::clone(&client.shard_manager);
        let start = client.start_autosharded();
        tokio::pin!(start);
        let signal = shutdown_signal();
        tokio::pin!(signal);
        let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let maintenance = async {
            loop {
                interval.tick().await;
                state.cooldowns.cleanup();
                crate::interactions::responses::cleanup();
                state
                    .voice_states
                    .sweep_inactive_voice_connections(&voice_manager)
                    .await;
            }
        };
        tokio::pin!(maintenance);
        let outcome = tokio::select! {
            result = &mut start => result.map_err(Into::into),
            signal = &mut signal => {
                tracing::info!(signal, "Shutting down Discord shards");
                self.set_state(ApplicationState::Stopped);
                if tokio::time::timeout(std::time::Duration::from_secs(15), shard_manager.shutdown_all()).await.is_err() {
                    tracing::warn!("Shard manager did not finish shutting down within 15 seconds");
                }
                match tokio::time::timeout(std::time::Duration::from_secs(15), &mut start).await {
                    Ok(result) => result.map_err(Into::into),
                    Err(_) => { tracing::warn!("Shard shutdown exceeded 15 seconds"); Ok(()) }
                }
            }
            _ = &mut maintenance => Ok(()),
        };
        let connections: Vec<_> = voice_manager.iter().map(|(guild_id, _)| guild_id).collect();
        let cleanup = async {
            shard_manager.shutdown_all().await;
            for guild_id in connections {
                if let Err(error) = voice_manager.remove(guild_id).await {
                    tracing::warn!(?error, ?guild_id, "Voice disconnect failed during shutdown");
                }
            }
        };
        if tokio::time::timeout(std::time::Duration::from_secs(10), cleanup)
            .await
            .is_err()
        {
            tracing::warn!("Final connection cleanup exceeded 10 seconds");
        }
        outcome
    }

    fn set_state(&self, next: ApplicationState) {
        set_shared_state(&self.state, next);
    }
}

pub(crate) fn set_shared_state(state: &Arc<RwLock<ApplicationState>>, next: ApplicationState) {
    let mut state = state.write();
    if *state == next {
        return;
    }

    let previous = *state;
    *state = next;
    tracing::info!(?previous, ?next, "DiscordApplicationRuntime state changed");
}

async fn shutdown_signal() -> &'static str {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};

        let Ok(mut terminate) = signal(SignalKind::terminate()) else {
            tracing::warn!("SIGTERM listener could not be registered; falling back to SIGINT");
            if let Err(error) = tokio::signal::ctrl_c().await {
                tracing::error!(?error, "SIGINT listener failed");
            }
            return "SIGINT";
        };

        tokio::select! {
            result = tokio::signal::ctrl_c() => {
                if let Err(error) = result {
                    tracing::error!(?error, "SIGINT listener failed");
                }
                "SIGINT"
            }
            _ = terminate.recv() => "SIGTERM",
        }
    }

    #[cfg(not(unix))]
    {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(?error, "shutdown listener failed");
        }
        "CTRL_C"
    }
}

#[must_use]
fn lily_intents() -> GatewayIntents {
    GatewayIntents::GUILDS
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::DIRECT_MESSAGES
        | GatewayIntents::MESSAGE_CONTENT
}
