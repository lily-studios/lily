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
    moderation::TimeoutHandler,
    utils::{EmbedOptions, embed::embed_color},
};

pub struct TimeoutCommand;

#[async_trait]
impl LilyCommand for TimeoutCommand {
    fn name(&self) -> &'static str {
        "timeout"
    }
    fn description(&self) -> &'static str {
        "Timeout moderation command."
    }

    fn create(&self) -> CreateCommand {
        let add =
            CreateCommandOption::new(CommandOptionType::SubCommand, "add", "Timeout a member.")
                .add_sub_option(
                    CreateCommandOption::new(CommandOptionType::User, "user", "Member to timeout.")
                        .required(true),
                )
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "duration",
                        "Timeout duration.",
                    )
                    .required(true)
                    .add_int_choice("15 Minutes", 15)
                    .add_int_choice("1 Hour", 60)
                    .add_int_choice("6 Hours", 360)
                    .add_int_choice("1 Day", 1_440)
                    .add_int_choice("7 Days", 10_080)
                    .add_int_choice("28 Days", 40_320),
                )
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::String,
                        "reason",
                        "Reason for timeout.",
                    )
                    .required(true),
                );
        let remove = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "Remove timeout from a member.",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "Member to remove timeout from.",
            )
            .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for removal.")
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
        state: &AppState,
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
            if !(1..=40_320).contains(&duration) {
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(embed_color::RED),
                        title: Some("Invalid Duration".into()),
                        description: Some(
                            "Timeout duration must be between **1 minute** and **28 days**.".into(),
                        ),
                        ..EmbedOptions::default()
                    }
                    .build(),
                    true,
                )
                .await?;
                return Ok(());
            }
            TimeoutHandler::timeout(ctx, state, interaction, target, &reason, duration).await?;
        } else if sub == "remove" {
            TimeoutHandler::untimeout(ctx, state, interaction, target, &reason).await?;
        }
        Ok(())
    }
}
