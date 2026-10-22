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

pub struct UserModerationCommand;

#[async_trait]
impl LilyCommand for UserModerationCommand {
    fn name(&self) -> &'static str {
        "user_moderation"
    }
    fn description(&self) -> &'static str {
        "Advanced member moderation utilities."
    }

    fn create(&self) -> CreateCommand {
        fn user() -> CreateCommandOption {
            CreateCommandOption::new(CommandOptionType::User, "user", "Target user").required(true)
        }
        fn reason() -> CreateCommandOption {
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason")
        }
        let simple = |name: &'static str, description: &'static str| {
            CreateCommandOption::new(CommandOptionType::SubCommand, name, description)
                .add_sub_option(user())
                .add_sub_option(reason())
        };
        let nickname_set = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "nickname-set",
            "Set a member nickname.",
        )
        .add_sub_option(user())
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::String, "nickname", "New nickname")
                .required(true),
        )
        .add_sub_option(reason());
        let role_add = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "role-add",
            "Add a role to a member.",
        )
        .add_sub_option(user())
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::Role, "role", "Role to add").required(true),
        )
        .add_sub_option(reason());
        let role_remove = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "role-remove",
            "Remove a role from a member.",
        )
        .add_sub_option(user())
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::Role, "role", "Role to remove")
                .required(true),
        )
        .add_sub_option(reason());
        let voice_move = CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "voice-move",
            "Move a member to another voice channel.",
        )
        .add_sub_option(user())
        .add_sub_option(
            CreateCommandOption::new(CommandOptionType::Channel, "channel", "Voice channel")
                .required(true),
        )
        .add_sub_option(reason());

        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(nickname_set)
            .add_option(simple("nickname-reset", "Reset a member nickname."))
            .add_option(role_add)
            .add_option(role_remove)
            .add_option(simple("role-clone", "Clone executor roles to a member."))
            .add_option(simple("role-purge", "Remove all roles from a member."))
            .add_option(voice_move)
            .add_option(simple(
                "voice-disconnect",
                "Disconnect a member from voice.",
            ))
    }

    fn settings(&self) -> CommandSettings {
        let mut settings = super::higher_settings(Permissions::MANAGE_ROLES);
        settings.permissions.rules.extend([
            crate::permissions::PermissionRule::Discord(Permissions::MANAGE_NICKNAMES.bits()),
            crate::permissions::PermissionRule::Discord(Permissions::MOVE_MEMBERS.bits()),
        ]);
        settings
    }

    async fn execute(
        &self,
        ctx: &Context,
        state: &AppState,
        _registry: &CommandRegistry,
        interaction: &CommandInteraction,
    ) -> anyhow::Result<()> {
        let Some(guild_id) = interaction.guild_id else {
            return Ok(());
        };
        let Some((sub, values)) = options::subcommand(&interaction.data.options) else {
            return Ok(());
        };
        let Some(target) = options::user_id(values, "user") else {
            return Ok(());
        };
        let permission = if sub.starts_with("nickname-") {
            Permissions::MANAGE_NICKNAMES
        } else if sub.starts_with("voice-") {
            Permissions::MOVE_MEMBERS
        } else {
            Permissions::MANAGE_ROLES
        };
        let subject = crate::interactions::registry::build_permission_subject(ctx, interaction);
        if !state
            .permissions
            .check(&subject, &super::higher_settings(permission).permissions)
        {
            return responses::access_denied(ctx, interaction).await;
        }
        let reason = options::string(values, "reason");
        let context = StaffModerationContext {
            guild_id,
            executor_id: interaction.user.id,
        };
        responses::defer_ephemeral(ctx, interaction).await?;

        let (title, result, success_text, failure_text) = match sub {
            "nickname-set" => {
                let nickname = options::string(values, "nickname").unwrap_or_default();
                let result = StaffModerationManager::set_nickname(
                    ctx,
                    context,
                    target,
                    Some(&nickname),
                    reason.as_deref(),
                )
                .await?;
                (
                    "Nickname Updated",
                    result,
                    format!("Set nickname for <@{target}>"),
                    "Failed to set nickname",
                )
            }
            "nickname-reset" => {
                let result = StaffModerationManager::set_nickname(
                    ctx,
                    context,
                    target,
                    None,
                    reason.as_deref(),
                )
                .await?;
                (
                    "Nickname Reset",
                    result,
                    format!("Reset nickname for <@{target}>"),
                    "Failed to reset nickname",
                )
            }
            "role-add" => {
                let Some(role) = options::role_id(values, "role") else {
                    return Ok(());
                };
                let result =
                    StaffModerationManager::add_role(ctx, context, target, role, reason.as_deref())
                        .await?;
                (
                    "Role Added",
                    result,
                    format!("Added <@&{role}> to <@{target}>"),
                    "Failed to add role",
                )
            }
            "role-remove" => {
                let Some(role) = options::role_id(values, "role") else {
                    return Ok(());
                };
                let result = StaffModerationManager::remove_role(
                    ctx,
                    context,
                    target,
                    role,
                    reason.as_deref(),
                )
                .await?;
                (
                    "Role Removed",
                    result,
                    format!("Removed <@&{role}> from <@{target}>"),
                    "Failed to remove role",
                )
            }
            "role-clone" => {
                let result =
                    StaffModerationManager::clone_roles(ctx, context, target, reason.as_deref())
                        .await?;
                (
                    "Roles Cloned",
                    result,
                    format!("Cloned roles to <@{target}>"),
                    "Failed to clone roles",
                )
            }
            "role-purge" => {
                let result =
                    StaffModerationManager::clear_roles(ctx, context, target, reason.as_deref())
                        .await?;
                (
                    "Roles Purged",
                    result,
                    format!("Removed all roles from <@{target}>"),
                    "Failed to purge roles",
                )
            }
            "voice-move" => {
                let Some(channel) = options::channel_id(values, "channel") else {
                    return Ok(());
                };
                let result = StaffModerationManager::move_voice_channel(
                    ctx,
                    context,
                    target,
                    channel,
                    reason.as_deref(),
                )
                .await?;
                (
                    "Voice Moved",
                    result,
                    format!("Moved <@{target}>"),
                    "Failed to move user",
                )
            }
            "voice-disconnect" => {
                let result = StaffModerationManager::disconnect_voice_channel(
                    ctx,
                    context,
                    target,
                    reason.as_deref(),
                )
                .await?;
                (
                    "Voice Disconnected",
                    result,
                    format!("Disconnected <@{target}>"),
                    "Failed to disconnect user",
                )
            }
            _ => return Ok(()),
        };

        responses::embed(
            ctx,
            interaction,
            EmbedOptions {
                title: Some(title.into()),
                description: Some(if result.success {
                    success_text
                } else {
                    failure_text.into()
                }),
                color: Some(if result.success {
                    embed_color::GREEN
                } else {
                    embed_color::RED
                }),
                ..EmbedOptions::default()
            }
            .build(),
            true,
        )
        .await
    }
}
