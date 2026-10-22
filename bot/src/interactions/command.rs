//! Command traits and settings shared by every application command.

use std::time::Duration;

use async_trait::async_trait;
use serenity::{
    builder::CreateCommand,
    client::Context,
    model::{application::CommandInteraction, permissions::Permissions},
};

use crate::{app::AppState, permissions::PermissionSet};

use super::CommandRegistry;

#[derive(Clone, Debug)]
pub struct CommandSettings {
    pub permissions: PermissionSet,
    pub required_bot_permissions: Vec<Permissions>,
    pub cooldown: Option<Duration>,
    pub active: bool,
    pub inactive_reason: Option<String>,
    pub load_to_discord: bool,
    pub hidden: bool,
    pub guild_only: bool,
    /// Modal-opening commands must respond directly, without deferral.
    pub defer_response: bool,
}

impl CommandSettings {
    #[must_use]
    pub fn new(permissions: PermissionSet) -> Self {
        Self {
            permissions,
            required_bot_permissions: Vec::new(),
            cooldown: None,
            active: true,
            inactive_reason: None,
            load_to_discord: true,
            hidden: false,
            guild_only: false,
            defer_response: true,
        }
    }

    #[must_use]
    pub fn cooldown(mut self, duration: Duration) -> Self {
        self.cooldown = Some(duration);
        self
    }

    #[must_use]
    pub fn required_bot_permissions(
        mut self,
        permissions: impl IntoIterator<Item = Permissions>,
    ) -> Self {
        self.required_bot_permissions = permissions.into_iter().collect();
        self
    }
}

#[async_trait]
pub trait LilyCommand: Send + Sync {
    fn name(&self) -> &'static str;
    fn description(&self) -> &'static str;
    fn create(&self) -> CreateCommand;
    fn settings(&self) -> CommandSettings;

    async fn execute(
        &self,
        ctx: &Context,
        state: &AppState,
        registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()>;
}
