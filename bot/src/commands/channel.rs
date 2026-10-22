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
    moderation::{ChannelControlManager, ChannelPermissionAction},
    utils::{EmbedOptions, embed::embed_color},
};

pub struct ChannelCommand;

#[async_trait]
impl LilyCommand for ChannelCommand {
    fn name(&self) -> &'static str {
        "channel"
    }
    fn description(&self) -> &'static str {
        "Channel moderation tools."
    }

    fn create(&self) -> CreateCommand {
        fn channel_option() -> CreateCommandOption {
            CreateCommandOption::new(CommandOptionType::Channel, "channel", "Channel")
                .required(true)
        }
        fn reason_option() -> CreateCommandOption {
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason")
        }
        let simple = |name: &'static str, description: &'static str| {
            CreateCommandOption::new(CommandOptionType::SubCommand, name, description)
                .add_sub_option(channel_option())
                .add_sub_option(reason_option())
        };
        let slowmode =
            CreateCommandOption::new(CommandOptionType::SubCommand, "slowmode", "Set slowmode.")
                .add_sub_option(channel_option())
                .add_sub_option(
                    CreateCommandOption::new(CommandOptionType::Integer, "seconds", "Seconds")
                        .required(true),
                )
                .add_sub_option(reason_option());
        let rename =
            CreateCommandOption::new(CommandOptionType::SubCommand, "rename", "Rename a channel.")
                .add_sub_option(channel_option())
                .add_sub_option(
                    CreateCommandOption::new(CommandOptionType::String, "name", "New name")
                        .required(true),
                )
                .add_sub_option(reason_option());

        CreateCommand::new(self.name())
            .description(self.description())
            .add_option(simple("lock", "Lock a channel."))
            .add_option(simple("unlock", "Unlock a channel."))
            .add_option(slowmode)
            .add_option(simple("hide", "Hide a channel."))
            .add_option(simple("unhide", "Unhide a channel."))
            .add_option(rename)
            .add_option(simple("clone", "Clone a channel."))
    }

    fn settings(&self) -> CommandSettings {
        let mut settings = super::higher_settings(Permissions::MANAGE_CHANNELS);
        settings
            .permissions
            .rules
            .push(crate::permissions::PermissionRule::Discord(
                Permissions::MANAGE_ROLES.bits(),
            ));
        settings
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
        let Some(channel_id) = options::channel_id(values, "channel") else {
            return Ok(());
        };
        let channel = channel_id.to_channel(&ctx.http).await?;
        anyhow::ensure!(
            matches!(channel, serenity::model::channel::Channel::Guild(ref channel) if Some(channel.guild_id) == interaction.guild_id),
            "Channel must belong to this server."
        );
        let required = if matches!(sub, "lock" | "unlock" | "hide" | "unhide") {
            Permissions::MANAGE_ROLES
        } else {
            Permissions::MANAGE_CHANNELS
        };
        let mut subject = crate::interactions::registry::build_permission_subject(ctx, interaction);
        if let serenity::model::channel::Channel::Guild(channel) = &channel {
            let member = interaction
                .member
                .as_deref()
                .ok_or_else(|| anyhow::anyhow!("Member information unavailable."))?;
            subject.discord_permissions = ctx
                .cache
                .guild(channel.guild_id)
                .ok_or_else(|| anyhow::anyhow!("Server information unavailable."))?
                .user_permissions_in(channel, member)
                .bits();
        }
        if !state
            .permissions
            .check(&subject, &super::higher_settings(required).permissions)
        {
            return responses::access_denied(ctx, interaction).await;
        }
        let reason = options::string(values, "reason");
        responses::defer_ephemeral(ctx, interaction).await?;

        let (title, success, success_text, fail_text) = match sub {
            "lock" => {
                let ok = ChannelControlManager::permission_action(
                    ctx,
                    channel_id,
                    ChannelPermissionAction::Lock,
                    reason.as_deref(),
                )
                .await
                .is_ok_and(|success| success);
                (
                    "Channel Locked",
                    ok,
                    format!("Locked <#{channel_id}>"),
                    "Failed to lock channel".into(),
                )
            }
            "unlock" => {
                let ok = ChannelControlManager::permission_action(
                    ctx,
                    channel_id,
                    ChannelPermissionAction::Unlock,
                    reason.as_deref(),
                )
                .await
                .is_ok_and(|success| success);
                (
                    "Channel Unlocked",
                    ok,
                    format!("Unlocked <#{channel_id}>"),
                    "Failed to unlock channel".into(),
                )
            }
            "slowmode" => {
                let seconds = options::integer(values, "seconds").unwrap_or_default();
                let ok =
                    ChannelControlManager::slowmode(ctx, channel_id, seconds, reason.as_deref())
                        .await
                        .is_ok_and(|success| success);
                (
                    "Slowmode Updated",
                    ok,
                    format!("Set slowmode of <#{channel_id}> to {seconds}s"),
                    "Failed to set slowmode".into(),
                )
            }
            "hide" => {
                let ok = ChannelControlManager::permission_action(
                    ctx,
                    channel_id,
                    ChannelPermissionAction::Hide,
                    reason.as_deref(),
                )
                .await
                .is_ok_and(|success| success);
                (
                    "Channel Hidden",
                    ok,
                    format!("Hidden <#{channel_id}>"),
                    "Failed to hide channel".into(),
                )
            }
            "unhide" => {
                let ok = ChannelControlManager::permission_action(
                    ctx,
                    channel_id,
                    ChannelPermissionAction::Unhide,
                    reason.as_deref(),
                )
                .await
                .is_ok_and(|success| success);
                (
                    "Channel Unhidden",
                    ok,
                    format!("Unhidden <#{channel_id}>"),
                    "Failed to unhide channel".into(),
                )
            }
            "rename" => {
                let name = options::string(values, "name").unwrap_or_default();
                let ok = ChannelControlManager::rename(ctx, channel_id, &name, reason.as_deref())
                    .await
                    .is_ok_and(|success| success);
                (
                    "Channel Renamed",
                    ok,
                    format!("Renamed <#{channel_id}> to **{name}**"),
                    "Failed to rename channel".into(),
                )
            }
            "clone" => {
                match ChannelControlManager::clone(ctx, channel_id, reason.as_deref()).await {
                    Ok(Some(new_id)) => (
                        "Channel Cloned",
                        true,
                        format!("Cloned <#{channel_id}> → <#{new_id}>"),
                        "Failed to clone channel".into(),
                    ),
                    _ => (
                        "Channel Cloned",
                        false,
                        String::new(),
                        "Failed to clone channel".into(),
                    ),
                }
            }
            _ => return Ok(()),
        };

        responses::embed(
            ctx,
            interaction,
            EmbedOptions {
                title: Some(title.into()),
                description: Some(if success { success_text } else { fail_text }),
                color: Some(if success {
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
