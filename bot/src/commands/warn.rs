use async_trait::async_trait;
use serenity::{
    builder::{CreateCommand, CreateCommandOption},
    client::Context,
    model::{
        Timestamp,
        application::{CommandInteraction, CommandOptionType},
        permissions::Permissions,
    },
};

use crate::{
    app::AppState,
    interactions::{CommandRegistry, CommandSettings, LilyCommand, options, responses},
    moderation::WarnHandler,
    utils::{EmbedOptions, embed::embed_color},
};

pub struct WarnCommand;

#[async_trait]
impl LilyCommand for WarnCommand {
    fn name(&self) -> &'static str {
        "warn"
    }
    fn description(&self) -> &'static str {
        "Manage warnings for members."
    }

    fn create(&self) -> CreateCommand {
        let add = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "add",
            "Add a warning to a user.",
        )
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "User to warn")
                .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason").required(true),
        );
        let list = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "list",
            "List warnings for a user.",
        )
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "User to check")
                .required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "page",
                "History page (20 records per page)",
            )
            .min_int_value(1)
            .max_int_value(100_000),
        );
        let edit = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "edit",
            "Edit a warning reason.",
        )
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::String, "caseid", "Case ID").required(true),
        )
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "New reason")
                .required(true),
        );
        let remove =
            CreateCommandOption::new(CommandOptionType::SubCommand, "remove", "Remove a warning.")
                .add_sub_option(
                    CreateCommandOption::new(CommandOptionType::String, "caseid", "Case ID")
                        .required(true),
                );
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(add)
            .add_option(list)
            .add_option(edit)
            .add_option(remove)
    }

    fn settings(&self) -> CommandSettings {
        super::middle_settings(Permissions::MODERATE_MEMBERS)
    }

    async fn execute(
        &self,
        ctx: &Context,
        state: &AppState,
        _registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        let guild_id = interaction
            .guild_id
            .ok_or_else(|| anyhow::anyhow!("This command requires a server."))?;
        let Some((sub, values)) = options::subcommand(&interaction.data.options) else {
            return Ok(());
        };
        match sub {
            "add" => {
                let Some(user_id) = options::user_id(values, "user") else {
                    return Ok(());
                };
                let reason = options::string(values, "reason").unwrap_or_default();
                WarnHandler::warn(ctx, state, interaction, user_id, &reason).await?;
            }
            "list" => {
                let Some(user_id) = options::user_id(values, "user") else {
                    return Ok(());
                };
                let user = user_id.to_user(&ctx.http).await?;
                let page = u64::try_from(options::integer(values, "page").unwrap_or(1))?;
                let warns = WarnHandler::list(state, guild_id, user_id, page).await?;
                if warns.is_empty() {
                    responses::embed(
                        ctx,
                        interaction,
                        EmbedOptions {
                            color: Some(embed_color::BLUE),
                            title: Some(format!("Warnings for {}", user.tag())),
                            description: Some("No warnings found.".into()),
                            ..EmbedOptions::default()
                        }
                        .build(),
                        false,
                    )
                    .await?;
                    return Ok(());
                }
                let description = warns
                    .iter()
                    .take(20)
                    .enumerate()
                    .map(|(index, warning)| {
                        let case_id = warning
                            .metadata
                            .as_ref()
                            .and_then(|metadata| metadata.get_str("caseId").ok())
                            .unwrap_or("N/A");
                        let date = Timestamp::from_unix_timestamp(warning.created_at / 1000)
                            .map(|timestamp| timestamp.to_string())
                            .unwrap_or_else(|_| "Unknown".into());
                        format!(
                            "**#{}**\nCase: `{}`\nType: {}\nReason: {}\nModerator: <@{}>\nDate: {}",
                            index + 1,
                            case_id,
                            warning.case_type,
                            warning.reason,
                            warning.moderator_id,
                            date
                        )
                    })
                    .collect::<Vec<_>>()
                    .join("\n\n──────────────────\n\n");
                responses::embeds(
                    ctx,
                    interaction,
                    crate::utils::embed::description_pages(
                        &format!("Warnings for {} — page {page}", user.tag()),
                        &description,
                        embed_color::BLUE,
                    ),
                    true,
                )
                .await?;
            }
            "edit" => {
                let case_id = options::string(values, "caseid").unwrap_or_default();
                let reason = options::string(values, "reason").unwrap_or_default();
                let ok = WarnHandler::edit(state, guild_id, &case_id, &reason).await?;
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(if ok {
                            embed_color::GREEN
                        } else {
                            embed_color::RED
                        }),
                        title: Some(if ok { "Updated" } else { "Error" }.into()),
                        description: Some(
                            if ok {
                                "Warning updated successfully."
                            } else {
                                "Warning not found."
                            }
                            .into(),
                        ),
                        ..EmbedOptions::default()
                    }
                    .build(),
                    false,
                )
                .await?;
            }
            "remove" => {
                let case_id = options::string(values, "caseid").unwrap_or_default();
                let ok = WarnHandler::remove(state, guild_id, &case_id).await?;
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(if ok {
                            embed_color::GREEN
                        } else {
                            embed_color::RED
                        }),
                        title: Some(if ok { "Removed" } else { "Error" }.into()),
                        description: Some(
                            if ok {
                                "Warning removed successfully."
                            } else {
                                "Warning not found."
                            }
                            .into(),
                        ),
                        ..EmbedOptions::default()
                    }
                    .build(),
                    false,
                )
                .await?;
            }
            _ => {}
        }
        Ok(())
    }
}
