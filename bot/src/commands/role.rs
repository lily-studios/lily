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
    moderation::{StaffModerationContext, StaffModerationManager},
    utils::{EmbedOptions, embed::embed_color},
};

pub struct RoleCommand;

#[async_trait]
impl LilyCommand for RoleCommand {
    fn name(&self) -> &'static str {
        "role"
    }
    fn description(&self) -> &'static str {
        "Role management system."
    }

    fn create(&self) -> CreateCommand {
        let user = || {
            CreateCommandOption::new(CommandOptionType::User, "user", "Target user").required(true)
        };
        let add = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "add",
            "Add a role to a user.",
        )
        .add_sub_option(user())
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::Role, "role", "Role to add").required(true),
        );
        let remove = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "Remove a role from a user.",
        )
        .add_sub_option(user())
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::Role, "role", "Role to remove")
                .required(true),
        );
        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(add)
            .add_option(remove)
    }

    fn settings(&self) -> CommandSettings {
        super::middle_settings(Permissions::MANAGE_ROLES)
            .required_bot_permissions([Permissions::MANAGE_ROLES])
    }

    async fn execute(
        &self,
        ctx: &Context,
        _state: &AppState,
        _registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(());
        };
        let Some((sub, values)) = options::subcommand(&interaction.data.options) else {
            return Ok(());
        };
        let Some(user_id) = options::user_id(values, "user") else {
            return Ok(());
        };
        let Some(role_id) = options::role_id(values, "role") else {
            return Ok(());
        };
        responses::defer_ephemeral(ctx, interaction).await?;
        let context = StaffModerationContext {
            guild_id,
            executor_id: interaction.user.id,
        };
        let member = guild_id.member(&ctx.http, user_id).await?;
        let result = match sub {
            "add" => StaffModerationManager::add_role(ctx, context, user_id, role_id, None).await,
            "remove" => {
                StaffModerationManager::remove_role(ctx, context, user_id, role_id, None).await
            }
            _ => return Ok(()),
        };
        match result {
            Ok(_) => {
                let (color, title, verb) = if sub == "add" {
                    (embed_color::GREEN, "Role Added", "Added")
                } else {
                    (embed_color::RED, "Role Removed", "Removed")
                };
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(color),
                        title: Some(title.into()),
                        description: Some(format!(
                            "{verb} <@&{role_id}> {} {}",
                            if sub == "add" { "to" } else { "from" },
                            member.user.tag()
                        )),
                        ..EmbedOptions::default()
                    }
                    .build(),
                    false,
                )
                .await?;
            }
            Err(error) => {
                tracing::warn!(?error, "Role change rejected");
                responses::embed(
                    ctx,
                    interaction,
                    EmbedOptions {
                        color: Some(embed_color::RED),
                        title: Some("Error".into()),
                        description: Some(
                            "Role could not be changed. Check permissions and role hierarchy."
                                .into(),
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
