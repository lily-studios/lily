use async_trait::async_trait;
use serenity::{
    builder::{CreateCommand, CreateCommandOption},
    client::Context,
    model::{
        application::{CommandInteraction, CommandOptionType},
        permissions::Permissions,
    },
};

use crate::{
    app::AppState,
    interactions::{CommandRegistry, CommandSettings, LilyCommand, options, responses},
    moderation::MuteHandler,
    utils::{EmbedOptions, embed::embed_color},
};

pub struct MuteCommand;

#[async_trait]
impl LilyCommand for MuteCommand {
    fn name(&self) -> &'static str {
        "mute"
    }
    fn description(&self) -> &'static str {
        "Mute moderation command."
    }

    fn create(&self) -> CreateCommand {
        fn user() -> CreateCommandOption {
            CreateCommandOption::new(CommandOptionType::User, "user", "Member to mute.")
                .required(true)
        }
        let add = CreateCommandOption::new(CommandOptionType::SubCommand, "add", "Mute a member.")
            .add_sub_option(user())
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "duration",
                    "Duration in minutes.",
                )
                .required(true)
                .min_int_value(1)
                .max_int_value(40_320),
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for mute.")
                    .required(true),
            );
        let remove =
            CreateCommandOption::new(CommandOptionType::SubCommand, "remove", "Unmute a member.")
                .add_sub_option(
                    CreateCommandOption::new(CommandOptionType::User, "user", "Member to unmute.")
                        .required(true),
                )
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::String,
                        "reason",
                        "Reason for unmute.",
                    )
                    .required(true),
                );
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(add)
            .add_option(remove)
    }

    fn settings(&self) -> CommandSettings {
        super::middle_settings(Permissions::MODERATE_MEMBERS)
            .required_bot_permissions([Permissions::MODERATE_MEMBERS])
    }

    async fn execute(
        &self,
        ctx: &Context,
        _state: &AppState,
        _registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        let Some((sub, values)) = options::subcommand(&interaction.data.options) else {
            return Ok(());
        };
        let Some(target) = options::user_id(values, "user") else {
            responses::embed(
                ctx,
                interaction,
                EmbedOptions {
                    color: Some(embed_color::RED),
                    title: Some("Error".into()),
                    description: Some("Member not found.".into()),
                    ..EmbedOptions::default()
                }
                .build(),
                true,
            )
            .await?;
            return Ok(());
        };
        let reason = options::string(values, "reason").unwrap_or_default();

        if sub == "add" {
            let duration = options::integer(values, "duration").unwrap_or_default();
            MuteHandler::mute(
                ctx,
                interaction,
                target,
                duration.saturating_mul(60_000),
                &reason,
            )
            .await?;
        } else if sub == "remove" {
            MuteHandler::unmute(ctx, interaction, target, &reason).await?;
        }
        Ok(())
    }
}
