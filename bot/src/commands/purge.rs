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
    moderation::{MessagePurgeManager, PurgeOptions},
    utils::{EmbedOptions, embed::embed_color},
};

pub struct PurgeCommand;

#[async_trait]
impl LilyCommand for PurgeCommand {
    fn name(&self) -> &'static str {
        "purge"
    }
    fn description(&self) -> &'static str {
        "Message purge system."
    }

    fn create(&self) -> CreateCommand {
        let messages =
            CreateCommandOption::new(CommandOptionType::SubCommand, "messages", "Purge messages.")
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "amount",
                        "Number of recent messages to scan (1–100).",
                    )
                    .required(true)
                    .min_int_value(1)
                    .max_int_value(100),
                )
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::User,
                    "user",
                    "Filter by user.",
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::String,
                    "contains",
                    "Filter messages containing text.",
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "bots",
                    "Only bot messages.",
                ))
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "attachments",
                    "Only messages with attachments.",
                ));
        let all = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "all",
            "Bulk purge without filters.",
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "amount",
                "Number of recent messages to scan (1–100).",
            )
            .required(true)
            .min_int_value(1)
            .max_int_value(100),
        );
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(messages)
            .add_option(all)
    }

    fn settings(&self) -> CommandSettings {
        super::higher_settings(Permissions::MANAGE_MESSAGES)
            .required_bot_permissions([Permissions::MANAGE_MESSAGES])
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
        let amount = options::integer(values, "amount").unwrap_or_default();
        if !(1..=100).contains(&amount) {
            let description = if sub == "messages" {
                "You can only delete between **1–100 messages**.\nDiscord bulk delete limit is 100 messages."
            } else {
                "You can only purge between **1–100 messages**."
            };
            responses::embed(
                ctx,
                interaction,
                EmbedOptions {
                    color: Some(embed_color::RED),
                    title: Some("Invalid Amount".into()),
                    description: Some(description.into()),
                    ..EmbedOptions::default()
                }
                .build(),
                false,
            )
            .await?;
            return Ok(());
        }

        let (target_user_id, contains_text, include_bots, include_attachments) =
            if sub == "messages" {
                (
                    options::user_id(values, "user"),
                    options::string(values, "contains"),
                    options::boolean(values, "bots").unwrap_or(false),
                    options::boolean(values, "attachments").unwrap_or(false),
                )
            } else {
                (None, None, false, false)
            };

        let purge = PurgeOptions {
            amount: usize::try_from(amount)?,
            target_user_id,
            contains_text,
            include_bots,
            include_attachments,
        };
        match MessagePurgeManager::execute(ctx, interaction.channel_id, purge).await {
            Ok(result) => {
                let (color, title) = if sub == "all" {
                    (embed_color::RED, "Bulk Purge Complete")
                } else {
                    (embed_color::GREEN, "Purge Complete")
                };
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(color),
                        title: Some(title.into()),
                        description: Some(format!(
                            "**Requested:** {}\n**Scanned:** {}\n**Deleted:** {}",
                            result.requested_amount,
                            result.scanned_messages,
                            result.deleted_messages
                        )),
                        ..EmbedOptions::default()
                    }
                    .build(),
                    false,
                )
                .await?;
            }
            Err(error) => {
                tracing::error!(?error, "purge command failed");
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(embed_color::RED),
                        title: Some("Error".into()),
                        description: Some(
                            "An error occurred while processing the purge command.".into(),
                        ),
                        ..EmbedOptions::default()
                    }
                    .build(),
                    false,
                )
                .await?;
            }
        }
        Ok(())
    }
}
