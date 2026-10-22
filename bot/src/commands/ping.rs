use std::time::Duration;

use async_trait::async_trait;
use serenity::{builder::CreateCommand, client::Context, model::application::CommandInteraction};

use crate::{
    app::AppState,
    interactions::{CommandRegistry, CommandSettings, LilyCommand, responses},
};

pub struct PingCommand;

#[async_trait]
impl LilyCommand for PingCommand {
    fn name(&self) -> &'static str {
        "ping"
    }
    fn description(&self) -> &'static str {
        "Replies with Pong!"
    }

    fn create(&self) -> CreateCommand {
        CreateCommand::new(self.name()).description(self.description())
    }

    fn settings(&self) -> CommandSettings {
        super::global_settings().cooldown(Duration::from_millis(100))
    }

    async fn execute(
        &self,
        ctx: &Context,
        _state: &AppState,
        _registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        responses::ephemeral_content(ctx, interaction, "Pong!").await
    }
}
