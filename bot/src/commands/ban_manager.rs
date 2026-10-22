use async_trait::async_trait;
use serenity::{
    builder::{CreateCommand, CreateCommandOption},
    client::Context,
    model::{
        application::{CommandInteraction, CommandOptionType},
        id::UserId,
        permissions::Permissions,
    },
};

use crate::{
    app::AppState,
    interactions::{CommandRegistry, CommandSettings, LilyCommand, options, responses},
    utils::{EmbedOptions, embed::embed_color},
};

pub struct BanManagerCommand;

#[async_trait]
impl LilyCommand for BanManagerCommand {
    fn name(&self) -> &'static str {
        "ban_manager"
    }
    fn description(&self) -> &'static str {
        "Ban moderation command."
    }

    fn create(&self) -> CreateCommand {
        let ban = CreateCommandOption::new(CommandOptionType::SubCommand, "ban", "Ban a member.")
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "Member to ban.")
                    .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for ban.")
                    .required(true),
            )
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::Boolean,
                "appealable",
                "Is this ban appealable?",
            ))
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "delete_messages",
                    "Days of messages to delete (0-7).",
                )
                .min_int_value(0)
                .max_int_value(7),
            );
        let unban =
            CreateCommandOption::new(CommandOptionType::SubCommand, "unban", "Unban a member.")
                .add_sub_option(
                    CreateCommandOption::new(
                        CommandOptionType::String,
                        "user_id",
                        "User ID to unban.",
                    )
                    .required(true),
                )
                .add_sub_option(CreateCommandOption::new(
                    CommandOptionType::String,
                    "reason",
                    "Reason for unban.",
                ));
        let list = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "list",
            "List banned members.",
        );
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(ban)
            .add_option(unban)
            .add_option(list)
    }

    fn settings(&self) -> CommandSettings {
        super::middle_settings(Permissions::BAN_MEMBERS)
            .required_bot_permissions([Permissions::BAN_MEMBERS])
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
        let result = match sub {
            "ban" => {
                let Some(user_id) = options::user_id(values, "user") else {
                    return Ok(());
                };
                let target = user_id.to_user(&ctx.http).await?;
                let reason = options::string(values, "reason").unwrap_or_default();
                let appealable = options::boolean(values, "appealable").unwrap_or(false);
                let delete_messages = options::integer(values, "delete_messages").unwrap_or(0);
                state
                    .bans
                    .ban(
                        ctx,
                        interaction,
                        &target,
                        crate::moderation::bans::BanOptions {
                            reason: &reason,
                            appealable,
                            delete_message_days: delete_messages,
                        },
                    )
                    .await
                    .map(|_| ())
            }
            "unban" => {
                let user_id_text = options::string(values, "user_id").unwrap_or_default();
                let Some(raw_id) = user_id_text
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .filter(|id| *id != 0)
                else {
                    responses::embed(
                        ctx,
                        interaction,
                        EmbedOptions {
                            color: Some(embed_color::RED),
                            title: Some("Error".into()),
                            description: Some("Failed to unban user (maybe not banned).".into()),
                            ..EmbedOptions::default()
                        }
                        .build(),
                        true,
                    )
                    .await?;
                    return Ok(());
                };
                let reason = options::string(values, "reason")
                    .unwrap_or_else(|| "No reason provided".into());
                state
                    .bans
                    .unban(ctx, interaction, UserId::new(raw_id), &reason)
                    .await
                    .map(|_| ())
            }
            "list" => state.bans.list(ctx, interaction).await.map(|_| ()),
            _ => Ok(()),
        };
        if let Err(error) = result {
            tracing::error!(?error, "ban command failed");
            responses::embed(
                ctx,
                interaction,
                EmbedOptions {
                    color: Some(embed_color::RED),
                    title: Some("Error".into()),
                    description: Some("An error occurred while processing the ban command.".into()),
                    ..EmbedOptions::default()
                }
                .build(),
                true,
            )
            .await?;
        }
        Ok(())
    }
}
